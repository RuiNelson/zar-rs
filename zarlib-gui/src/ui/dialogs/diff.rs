use super::super::*;
use super::operation::commit_selectable_option;

#[derive(Default)]
pub(in crate::ui) struct DiffDialog {
    pub(in crate::ui) open: bool,
    pub(in crate::ui) from_id: String,
    pub(in crate::ui) to_id: String,
    receiver: Option<Receiver<Result<operations::DiffResult, String>>>,
    result: Option<Result<operations::DiffResult, String>>,
}

fn format_size_delta(size: i128) -> String {
    let magnitude = size.unsigned_abs();
    let mut value = magnitude as f64;
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let sign = if size < 0 {
        "-"
    } else if size > 0 {
        "+"
    } else {
        ""
    };
    if unit == 0 {
        format!("{sign}{magnitude} B")
    } else {
        format!("{sign}{value:.2} {}", units[unit])
    }
}

fn total_size_change(diff: &operations::DiffResult) -> i128 {
    diff.added
        .values()
        .chain(diff.removed.values())
        .chain(diff.changed.values())
        .map(|entry| {
            i128::from(entry.new_size.unwrap_or(0)) - i128::from(entry.old_size.unwrap_or(0))
        })
        .sum()
}

fn range_indices(ids: &[String], from: &str, to: &str) -> Option<(usize, usize)> {
    let start = ids.iter().position(|id| id == from)?;
    let end = ids.iter().position(|id| id == to)?;
    (start <= end).then_some((start, end))
}

pub(super) fn diff_summary(diff: &operations::DiffResult) -> String {
    format!(
        "Added: {}, removed: {}, changed: {}; size change: {}",
        diff.added.len(),
        diff.removed.len(),
        diff.changed.len(),
        format_size_delta(total_size_change(diff))
    )
}

fn render_diff_entries(
    ui: &mut egui::Ui,
    title: &str,
    entries: &std::collections::BTreeMap<ArchivePath, operations::DiffEntry>,
    kind: char,
) {
    ui.strong(format!("{title} ({})", entries.len()));
    if entries.is_empty() {
        ui.weak("None");
        return;
    }
    egui::Grid::new(("diff-entries", title))
        .num_columns(3)
        .spacing([12.0, 3.0])
        .striped(true)
        .show(ui, |ui| {
            for (path, entry) in entries {
                ui.strong(kind.to_string());
                ui.label(path.to_string());
                let size = match (entry.old_size, entry.new_size) {
                    (Some(old), Some(new)) => {
                        format!("{} → {}", display_size(old), display_size(new))
                    }
                    (Some(old), None) => display_size(old),
                    (None, Some(new)) => display_size(new),
                    (None, None) => "n/a".to_owned(),
                };
                ui.label(size);
                ui.end_row();
            }
        });
}

fn render_diff_contents(
    ui: &mut egui::Ui,
    state: &mut DiffDialog,
    ids: &[String],
    names: &BTreeMap<String, String>,
    encrypted: &BTreeSet<String>,
    remembered_passwords: &BTreeMap<[u8; 4], String>,
    icons: &IconCache,
) -> bool {
    let running = state.receiver.is_some();
    let mut selection_changed = false;

    ui.add_enabled_ui(!running, |ui| {
        ui.horizontal(|ui| {
            ui.label("Start commit");
            let mut from = state.from_id.clone();
            let selected = names
                .get(&from)
                .map_or_else(|| from.clone(), |name| format!("{from} {name}"));
            egui::ComboBox::from_id_salt("diff-start-commit")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for id in ids {
                        let label = names
                            .get(id)
                            .map_or_else(|| id.clone(), |name| format!("{id} {name}"));
                        let response = commit_selectable_option(
                            ui,
                            icons,
                            id,
                            &label,
                            from == *id,
                            encrypted,
                            remembered_passwords,
                        );
                        if response.clicked() {
                            from.clone_from(id);
                        }
                    }
                });
            selection_changed |= from != state.from_id;
            state.from_id = from;
        });

        let first_index = ids.iter().position(|id| id == &state.from_id).unwrap_or(0);
        if range_indices(ids, &state.from_id, &state.to_id).is_none() {
            state.to_id.clone_from(&state.from_id);
            selection_changed = true;
        }

        ui.horizontal(|ui| {
            ui.label("End commit");
            let mut to = state.to_id.clone();
            let selected = names
                .get(&to)
                .map_or_else(|| to.clone(), |name| format!("{to} {name}"));
            egui::ComboBox::from_id_salt("diff-end-commit")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for id in ids.iter().skip(first_index) {
                        let label = names
                            .get(id)
                            .map_or_else(|| id.clone(), |name| format!("{id} {name}"));
                        let response = commit_selectable_option(
                            ui,
                            icons,
                            id,
                            &label,
                            to == *id,
                            encrypted,
                            remembered_passwords,
                        );
                        if response.clicked() {
                            to.clone_from(id);
                        }
                    }
                });
            selection_changed |= to != state.to_id;
            state.to_id = to;
        });
    });

    ui.separator();
    ui.weak("The range is inclusive. Equal commits compare to the predecessor.");
    ui.separator();
    let running = state.receiver.is_some();
    egui::ScrollArea::vertical()
        .id_salt("diff-results")
        .auto_shrink([false, false])
        .show(ui, |ui| match &state.result {
            Some(Ok(diff)) => {
                render_diff_entries(ui, "Added", &diff.added, '+');
                ui.separator();
                render_diff_entries(ui, "Removed", &diff.removed, '-');
                ui.separator();
                render_diff_entries(ui, "Changed", &diff.changed, '*');
                ui.separator();
                ui.strong(diff_summary(diff));
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            None if running => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Comparing commit snapshots...");
                });
            }
            None => {
                ui.weak("Choose a commit range, then select Compare.");
            }
        });
    selection_changed
}

impl ZargApp {
    pub(in crate::ui) fn can_diff_commits(&self) -> bool {
        !self.has_unsaved_changes
            && self.has_current_archive()
            && !self.commit_ids.is_empty()
            && self.imported_archive_dir.is_none()
            && self.operation.kind.is_none()
    }

    pub(in crate::ui) fn open_diff_dialog(&mut self) {
        if !self.can_diff_commits() {
            return;
        }
        self.diff_dialog.from_id = self.commit_ids[0].clone();
        self.diff_dialog.to_id = self.commit_ids.last().cloned().unwrap_or_default();
        self.diff_dialog.receiver = None;
        self.diff_dialog.result = None;
        self.diff_dialog.open = true;
    }

    pub(in crate::ui) fn poll_diff_dialog(&mut self, context: &egui::Context) {
        let Some(receiver) = &self.diff_dialog.receiver else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                self.diff_dialog.receiver = None;
                self.diff_dialog.result = Some(result);
                context.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => {
                context.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.diff_dialog.receiver = None;
                self.diff_dialog.result = Some(Err("Diff worker stopped unexpectedly.".to_owned()));
                context.request_repaint();
            }
        }
    }

    pub(in crate::ui) fn render_diff_dialog(&mut self, context: &egui::Context) {
        if !self.diff_dialog.open {
            return;
        }
        let viewport_id = egui::ViewportId::from_hash_of("diff-dialog");
        let size_key = "diff-commits";
        let size = self.dialog_size(size_key, [760.0, 560.0]);
        let mut actual_size = None;
        let mut open = true;
        let mut compare = false;
        let ids = self.commit_ids.clone();
        let names = self.commit_names.clone();
        let encrypted = self.encrypted_commit_ids.clone();
        let remembered_passwords = self.archive_passwords.clone();
        let icons = &self.icons;
        let state = &mut self.diff_dialog;
        let running = state.receiver.is_some();
        let passwords = password_set(&self.archive_passwords, self.archive_password.as_deref());
        let archive = self.read_archive.clone();

        context.show_viewport_immediate(
            viewport_id,
            Self::centered_dialog_viewport_builder(
                context,
                viewport_id,
                "Diff commits",
                size,
                true,
            ),
            |ui, _class| {
                ui.painter().rect_filled(
                    ui.max_rect(),
                    0.0,
                    ui.visuals().window_fill().to_opaque(),
                );
                actual_size = Self::viewport_inner_size(ui.ctx());
                if state.from_id.is_empty()
                    && let Some(first) = ids.first()
                {
                    state.from_id.clone_from(first);
                }
                if state.to_id.is_empty()
                    && let Some(last) = ids.last()
                {
                    state.to_id.clone_from(last);
                }
                if ui.ctx().input(|input| input.viewport().close_requested()) {
                    if running {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    } else {
                        open = false;
                    }
                }
                egui::Panel::bottom("diff-commits-actions")
                    .frame(egui::Frame::new().inner_margin(3))
                    .show_separator_line(false)
                    .show(ui, |ui| {
                        ui.separator();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if close_or_cancel(
                                icon_button(ui, icons, UiIcon::Close, "Close", !running),
                                !running,
                            ) {
                                open = false;
                            }
                            if icon_button(
                                ui,
                                icons,
                                UiIcon::Confirm,
                                "Compare",
                                !running && !state.from_id.is_empty() && !state.to_id.is_empty(),
                            )
                            .clicked()
                            {
                                compare = true;
                            }
                        });
                    });

                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(6))
                    .show(ui, |ui| {
                        let selection_changed = render_diff_contents(
                            ui,
                            state,
                            &ids,
                            &names,
                            &encrypted,
                            &remembered_passwords,
                            icons,
                        );
                        if selection_changed && !running {
                            state.result = None;
                        }
                    });
                if running {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                if !open {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            },
        );
        self.record_dialog_size(size_key, actual_size);
        self.diff_dialog.open = open;
        if compare && !self.diff_dialog.from_id.is_empty() && !self.diff_dialog.to_id.is_empty() {
            let from = self.diff_dialog.from_id.clone();
            let to = self.diff_dialog.to_id.clone();
            let (sender, receiver) = mpsc::channel();
            self.diff_dialog.receiver = Some(receiver);
            self.diff_dialog.result = None;
            std::thread::spawn(move || {
                let result =
                    operations::diff_archive_with_passwords(&archive, &from, &to, &passwords)
                        .map_err(|error| error.to_string());
                let _ = sender.send(result);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_size_change_includes_added_removed_and_modified_sizes() {
        let mut diff = operations::DiffResult::default();
        diff.added.insert(
            ArchivePath::new("added.txt").unwrap(),
            operations::DiffEntry {
                old_size: None,
                new_size: Some(2048),
            },
        );
        diff.removed.insert(
            ArchivePath::new("removed.txt").unwrap(),
            operations::DiffEntry {
                old_size: Some(1024),
                new_size: None,
            },
        );
        diff.changed.insert(
            ArchivePath::new("changed.txt").unwrap(),
            operations::DiffEntry {
                old_size: Some(10),
                new_size: Some(7),
            },
        );
        assert_eq!(total_size_change(&diff), 1021);
        assert_eq!(format_size_delta(total_size_change(&diff)), "+1021 B");
        assert_eq!(
            diff_summary(&diff),
            "Added: 1, removed: 1, changed: 1; size change: +1021 B"
        );
    }

    #[test]
    fn commit_range_is_inclusive_and_rejects_reversed_or_unknown_ids() {
        let ids = vec!["first".to_owned(), "middle".to_owned(), "last".to_owned()];
        assert_eq!(range_indices(&ids, "first", "last"), Some((0, 2)));
        assert_eq!(range_indices(&ids, "middle", "middle"), Some((1, 1)));
        assert_eq!(range_indices(&ids, "last", "first"), None);
        assert_eq!(range_indices(&ids, "missing", "last"), None);
    }

    #[test]
    fn dialog_renders_range_summary_entries_and_comparison_error() {
        fn collect_text(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect_text(shape, texts);
                    }
                }
                _ => {}
            }
        }

        let context = egui::Context::default();
        let mut diff = operations::DiffResult::default();
        diff.added.insert(
            ArchivePath::new("added.txt").unwrap(),
            operations::DiffEntry {
                old_size: None,
                new_size: Some(12),
            },
        );
        diff.removed.insert(
            ArchivePath::new("removed.txt").unwrap(),
            operations::DiffEntry {
                old_size: Some(7),
                new_size: None,
            },
        );
        diff.changed.insert(
            ArchivePath::new("changed.txt").unwrap(),
            operations::DiffEntry {
                old_size: Some(10),
                new_size: Some(15),
            },
        );
        let mut state = DiffDialog {
            open: true,
            from_id: "00000001".into(),
            to_id: "00000002".into(),
            result: Some(Ok(diff)),
            ..Default::default()
        };
        let ids = vec!["00000001".to_owned(), "00000002".to_owned()];
        let icons = IconCache::default();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                render_diff_contents(
                    ui,
                    &mut state,
                    &ids,
                    &BTreeMap::new(),
                    &BTreeSet::new(),
                    &BTreeMap::new(),
                    &icons,
                );
            },
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
        for expected in [
            "Start commit",
            "End commit",
            "Added (1)",
            "Removed (1)",
            "Changed (1)",
            "added.txt",
            "removed.txt",
            "changed.txt",
            "Added: 1, removed: 1, changed: 1; size change: +10 B",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "missing {expected:?}: {texts:?}"
            );
        }

        state.result = Some(Err("locked header".into()));
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                render_diff_contents(
                    ui,
                    &mut state,
                    &ids,
                    &BTreeMap::new(),
                    &BTreeSet::new(),
                    &BTreeMap::new(),
                    &icons,
                );
            },
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
        assert!(texts.iter().any(|text| text == "locked header"));
    }
}
