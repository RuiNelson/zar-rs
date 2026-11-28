use std::collections::BTreeSet;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;
use zarlib::ArchivePath;
use zarlib::operations::{FilterSet, GrepOptions, PasswordSet, PreparedGrep, Progress};

enum Command<'a> {
    Find(&'a str),
    Grep(&'a str, &'a str),
    Before(usize),
    After(usize),
    Chain(bool),
    Regex(bool),
    Case(bool),
    Word(bool),
    Help,
    Quit,
}

fn parse_command(line: &str) -> Result<Option<Command<'_>>, &'static str> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    let (command, args) = line
        .split_once(char::is_whitespace)
        .map_or((line, ""), |(command, args)| (command, args.trim_start()));
    match command {
        "/help" if args.is_empty() => Ok(Some(Command::Help)),
        "/quit" if args.is_empty() => Ok(Some(Command::Quit)),
        "/before" | "/after" => {
            let count = args
                .parse::<usize>()
                .map_err(|_| "expected a nonnegative context line count")?;
            Ok(Some(if command == "/before" {
                Command::Before(count)
            } else {
                Command::After(count)
            }))
        }
        "/chain" | "/regex" | "/case" | "/word" => {
            let enabled = match args {
                "0" => false,
                "1" => true,
                _ => {
                    return Err(match command {
                        "/chain" => "usage: /chain <0|1>",
                        "/regex" => "usage: /regex <0|1>",
                        "/case" => "usage: /case <0|1>",
                        _ => "usage: /word <0|1>",
                    });
                }
            };
            Ok(Some(match command {
                "/chain" => Command::Chain(enabled),
                "/regex" => Command::Regex(enabled),
                "/case" => Command::Case(enabled),
                _ => Command::Word(enabled),
            }))
        }
        "/find" | "/grep" => {
            let (filter, rest) =
                if let Some(quote) = args.chars().next().filter(|&ch| ch == '\'' || ch == '"') {
                    let remainder = &args[quote.len_utf8()..];
                    let end = remainder.find(quote).ok_or("unterminated quoted fnmatch")?;
                    let rest = &remainder[end + quote.len_utf8()..];
                    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                        return Err("expected whitespace after quoted fnmatch");
                    }
                    (&remainder[..end], rest.trim_start())
                } else {
                    args.split_once(char::is_whitespace)
                        .map_or((args, ""), |(filter, rest)| (filter, rest.trim_start()))
                };
            if filter.is_empty() {
                return Err("expected a fnmatch pattern");
            }
            match command {
                "/find" if rest.is_empty() => Ok(Some(Command::Find(filter))),
                "/grep" if !rest.is_empty() => Ok(Some(Command::Grep(filter, rest))),
                "/find" => Err("usage: /find <fnmatch>"),
                _ => Err("usage: /grep <fnmatch> <pattern>"),
            }
        }
        "/help" => Err("usage: /help"),
        "/quit" => Err("usage: /quit"),
        _ => Err("unknown command; use /help for available commands"),
    }
}

struct SearchCancellation(AtomicBool);

impl Progress for SearchCancellation {
    fn message(&self, _: &str) {}
    fn advance(&self, _: u64) {}
    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

struct RawMode;

impl RawMode {
    fn enter() -> io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }

    fn finish(self) -> io::Result<()> {
        let result = crossterm::terminal::disable_raw_mode();
        if result.is_ok() {
            std::mem::forget(self);
        }
        result
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        if let Err(error) = crossterm::terminal::disable_raw_mode() {
            eprintln!("zarc grep: cannot restore terminal: {error}");
        }
    }
}

fn search(
    prepared: &PreparedGrep,
    filter: &str,
    pattern: &str,
    before: usize,
    after: usize,
    previous: Option<&BTreeSet<ArchivePath>>,
) -> Result<Option<BTreeSet<ArchivePath>>, Box<dyn std::error::Error>> {
    let mut filters =
        FilterSet::from_patterns(&[filter.to_owned()], &[], &[], &[], &[] as &[&Path])?;
    if let Some(previous) = previous {
        filters.restrict_to_paths(previous.iter().cloned());
    }
    let cancellation = SearchCancellation(AtomicBool::new(false));
    let matches = Mutex::new(BTreeSet::new());
    let terminal = io::stdin().is_terminal();
    let terminal_raw_output = terminal && io::stdout().is_terminal();
    let run = || {
        prepared
            .search_with_filters(
                &filters,
                pattern,
                before,
                after,
                Some(&cancellation),
                &|path, line| {
                    if line.is_match {
                        matches
                            .lock()
                            .map_err(|_| io::Error::other("search matches lock poisoned"))?
                            .insert(path.clone());
                    }
                    super::write_grep_line(
                        &mut io::stdout().lock(),
                        path,
                        &line,
                        terminal_raw_output,
                    )
                },
            )
            .map_err(|error| error.to_string())
    };
    let result = if terminal {
        let raw = RawMode::enter()?;
        let result = std::thread::scope(|scope| {
            let worker = scope.spawn(run);
            let input_result = loop {
                if worker.is_finished() {
                    break Ok(());
                }
                match event::poll(Duration::from_millis(25)) {
                    Ok(false) => {}
                    Ok(true) => match event::read() {
                        Ok(Event::Key(key))
                            if key.code == KeyCode::Esc && key.kind != KeyEventKind::Release =>
                        {
                            cancellation.0.store(true, Ordering::Relaxed);
                            break Ok(());
                        }
                        Ok(_) => {}
                        Err(error) => break Err(error),
                    },
                    Err(error) => break Err(error),
                }
            };
            if input_result.is_err() {
                cancellation.0.store(true, Ordering::Relaxed);
            }
            let result = worker
                .join()
                .map_err(|_| io::Error::other("search worker panicked"))?;
            input_result?;
            Ok::<_, io::Error>(result)
        });
        raw.finish()?;
        result?
    } else {
        run()
    };
    match result {
        Ok(()) => Ok(Some(
            matches
                .into_inner()
                .map_err(|_| "search matches lock poisoned")?,
        )),
        Err(error) if cancellation.is_cancelled() && error.contains("operation cancelled") => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn run(
    archive: &str,
    passwords: &PasswordSet,
    options: &GrepOptions<'_>,
) -> Result<u8, Box<dyn std::error::Error>> {
    let prepared = PreparedGrep::new(archive, options.to, passwords, None)?;
    let mut editor = DefaultEditor::new()?;
    let mut before = options.before;
    let mut after = options.after;
    let mut chain = false;
    let mut previous = None;
    let mut regex = true;
    let mut case_sensitive = true;
    let mut word = false;
    loop {
        let line = match editor.readline("zarc grep> ") {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) => continue,
            Err(ReadlineError::Eof) => break,
            Err(error) => return Err(error.into()),
        };
        if !line.trim().is_empty() {
            editor.add_history_entry(line.as_str())?;
        }
        let command = match parse_command(&line) {
            Ok(Some(command)) => command,
            Ok(None) => continue,
            Err(error) => {
                eprintln!("zarc grep: {error}");
                continue;
            }
        };
        match command {
            Command::Help => {
                let stdout = io::stdout();
                let mut output = stdout.lock();
                writeln!(
                    output,
                    "/find <fnmatch>         List matching archive paths"
                )?;
                writeln!(output, "/grep <fnmatch> <pattern> Search matching files")?;
                writeln!(output, "/before <cnt>           Set before-context lines")?;
                writeln!(output, "/after <cnt>            Set after-context lines")?;
                writeln!(
                    output,
                    "/chain <0|1>            Disable or start a new grep chain"
                )?;
                writeln!(output, "/regex <0|1>            Use literal text or regex")?;
                writeln!(
                    output,
                    "/case <0|1>             Disable or enable case sensitivity"
                )?;
                writeln!(
                    output,
                    "/word <0|1>             Disable or enable word boundaries"
                )?;
                writeln!(output, "/help                   Show this help")?;
                writeln!(output, "/quit                   Exit the shell")?;
                writeln!(output, "Press Esc to cancel a running grep.")?;
                output.flush()?;
            }
            Command::Quit => break,
            Command::Before(count) => before = count,
            Command::After(count) => after = count,
            Command::Chain(enabled) => {
                chain = enabled;
                previous = None;
            }
            Command::Regex(enabled) => regex = enabled,
            Command::Case(enabled) => case_sensitive = enabled,
            Command::Word(enabled) => word = enabled,
            Command::Find(filter) => {
                let result = (|| {
                    let filters = FilterSet::from_patterns(
                        &[filter.to_owned()],
                        &[],
                        &[],
                        &[],
                        &[] as &[&Path],
                    )?;
                    prepared.check_unchanged()?;
                    Ok::<_, Box<dyn std::error::Error>>(filters)
                })();
                match result {
                    Ok(filters) => {
                        let stdout = io::stdout();
                        let mut output = stdout.lock();
                        for (path, _) in prepared.toc().iter() {
                            if filters.includes(path.as_str(), false) {
                                writeln!(output, "{path}")?;
                            }
                        }
                        output.flush()?;
                    }
                    Err(error) => eprintln!("zarc grep: {error}"),
                }
            }
            Command::Grep(filter, pattern) => {
                let pattern = if regex {
                    pattern.to_owned()
                } else {
                    regex::escape(pattern)
                };
                let pattern = if word {
                    format!(r"(?<!\w)(?:{pattern})(?!\w)")
                } else {
                    pattern
                };
                let pattern = if case_sensitive {
                    pattern
                } else {
                    format!("(?i){pattern}")
                };
                match search(
                    &prepared,
                    filter,
                    &pattern,
                    before,
                    after,
                    previous.as_ref(),
                ) {
                    Ok(Some(matches)) if chain => previous = Some(matches),
                    Ok(Some(_)) => {}
                    Ok(None) => eprintln!("zarc grep: search cancelled"),
                    Err(error) => eprintln!("zarc grep: {error}"),
                }
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_reports_matched_paths_and_rejects_invalid_patterns() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("notes.txt");
        std::fs::write(&input, "first line\nneedle here\nlast line\n").unwrap();
        let archive = directory.path().join("search.zar");
        zarlib::operations::create_archive(archive.to_str().unwrap(), &[input]).unwrap();
        let passwords = PasswordSet::default();
        let prepared =
            PreparedGrep::new(archive.to_str().unwrap(), None, &passwords, None).unwrap();

        let matches = search(&prepared, "*.txt", "needle", 1, 1, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            matches,
            BTreeSet::from([ArchivePath::new("notes.txt").unwrap()])
        );
        assert!(search(&prepared, "*.txt", "(", 0, 0, None).is_err());
        assert!(
            search(&prepared, "*.txt", "needle", 0, 0, Some(&BTreeSet::new()))
                .unwrap()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn parses_grep_shell_commands_and_rejects_invalid_syntax() {
        assert!(parse_command(" \t").unwrap().is_none());
        assert!(matches!(
            parse_command("/help").unwrap(),
            Some(Command::Help)
        ));
        assert!(matches!(
            parse_command("/quit").unwrap(),
            Some(Command::Quit)
        ));
        assert!(matches!(
            parse_command("/before 12").unwrap(),
            Some(Command::Before(12))
        ));
        assert!(matches!(
            parse_command("/after 0").unwrap(),
            Some(Command::After(0))
        ));
        assert!(parse_command("/before -1").is_err());
        for (command, zero, one) in [
            ("/chain", 0, 1),
            ("/regex", 0, 1),
            ("/case", 0, 1),
            ("/word", 0, 1),
        ] {
            assert!(parse_command(&format!("{command} {zero}")).is_ok());
            assert!(parse_command(&format!("{command} {one}")).is_ok());
            assert!(parse_command(&format!("{command} yes")).is_err());
        }
        assert!(matches!(
            parse_command("/find *.txt").unwrap(),
            Some(Command::Find("*.txt"))
        ));
        assert!(matches!(
            parse_command("/find 'docs/*.txt'").unwrap(),
            Some(Command::Find("docs/*.txt"))
        ));
        assert!(matches!(
            parse_command("/grep \"docs/*.txt\" needle").unwrap(),
            Some(Command::Grep("docs/*.txt", "needle"))
        ));
        for command in [
            "/find",
            "/find ''",
            "/find '*.txt'joined",
            "/find *.txt extra",
            "/grep *.txt",
            "/grep *.txt ",
            "/grep \"unterminated needle",
            "/help extra",
            "/quit extra",
            "/unknown",
        ] {
            assert!(parse_command(command).is_err(), "{command}");
        }
    }
}
