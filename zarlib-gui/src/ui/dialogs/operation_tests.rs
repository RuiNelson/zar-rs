use super::*;

fn collect_text(shape: &egui::Shape, texts: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => {
            let label = text.galley.job.text.clone();
            if !label.is_empty() {
                texts.push(label);
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text(shape, texts);
            }
        }
        _ => {}
    }
}

fn collect_text_positions(shape: &egui::Shape, output: &mut Vec<(String, egui::Pos2)>) {
    match shape {
        egui::Shape::Text(text) => output.push((
            text.galley.job.text.clone(),
            text.pos + text.galley.size() * 0.5,
        )),
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text_positions(shape, output);
            }
        }
        _ => {}
    }
}

fn run_frame(context: &egui::Context, render: impl FnMut(&mut egui::Ui)) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 1400.0),
        )),
        ..Default::default()
    };
    context.run_ui(input, render).drop_without_applying_deltas();
}

fn form(kind: OperationKind, archive: &str) -> OperationForm {
    let mut form = OperationForm::new(kind, archive);
    form.commit_ids = vec!["first".into(), "middle".into(), "last".into()];
    form.from_id = "first".into();
    form.to_id = "last".into();
    form.to = "last".into();
    form
}

#[test]
fn encrypted_commit_indicators_follow_encryption_and_verified_password_state() {
    let id = "00000001";
    let encrypted = std::collections::BTreeSet::from([id.to_owned()]);
    let mut passwords = std::collections::BTreeMap::new();

    assert_eq!(
        commit_indicator_icon(id, &encrypted, &passwords),
        Some(UiIcon::Lock)
    );
    assert_eq!(
        commit_indicator_icon("00000002", &encrypted, &passwords),
        None
    );

    passwords.insert(1_u32.to_le_bytes(), "verified".to_owned());
    assert_eq!(
        commit_indicator_icon(id, &encrypted, &passwords),
        Some(UiIcon::Unlock)
    );
    assert_eq!(
        commit_indicator_icon("not-a-commit-id", &encrypted, &passwords),
        None
    );
}

#[test]
fn locked_commit_count_excludes_verified_commit_passwords() {
    let encrypted = std::collections::BTreeSet::from([
        "00000001".to_owned(),
        "00000002".to_owned(),
        "00000003".to_owned(),
    ]);
    let passwords =
        std::collections::BTreeMap::from([(2_u32.to_le_bytes(), "verified".to_owned())]);

    assert_eq!(locked_commit_count(&encrypted, &passwords), 2);
    assert_eq!(
        locked_commit_count(&std::collections::BTreeSet::new(), &passwords),
        0
    );
}

#[test]
fn saved_default_password_prefills_new_and_add_forms_and_enables_encryption() {
    let app = ZargApp {
        default_password: "from-password-safe".into(),
        ..Default::default()
    };

    for kind in [OperationKind::NewArchive, OperationKind::AddToArchive] {
        let form = app.new_operation_form(kind, "archive.zar");
        assert_eq!(form.password, "from-password-safe");
        assert_eq!(form.password_confirm, "from-password-safe");
        assert!(form.password_is_set);
    }
}

#[test]
fn operation_kinds_have_distinct_titles_and_dialog_size_keys() {
    let kinds = [
        OperationKind::NewArchive,
        OperationKind::AddToArchive,
        OperationKind::RemoveEntries,
        OperationKind::JoinCommits,
        OperationKind::RemoveCommits,
        OperationKind::UndoCommits,
        OperationKind::ChangeCommits,
        OperationKind::CustomMetadata,
        OperationKind::TestArchive,
        OperationKind::ListArchive,
        OperationKind::ExtractArchive,
    ];
    let titles: std::collections::BTreeSet<_> = kinds.iter().map(|kind| kind.title()).collect();
    let keys: std::collections::BTreeSet<_> =
        kinds.iter().map(|kind| kind.dialog_size_key()).collect();
    assert_eq!(titles.len(), kinds.len());
    assert_eq!(keys.len(), kinds.len());
    for kind in kinds {
        assert_eq!(kind.needs_archive(), kind != OperationKind::NewArchive);
    }
}

#[test]
fn all_operation_dialogs_render_with_representative_state() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.txt");
    std::fs::write(&input, b"content").unwrap();
    for kind in [
        OperationKind::NewArchive,
        OperationKind::AddToArchive,
        OperationKind::JoinCommits,
        OperationKind::RemoveCommits,
        OperationKind::UndoCommits,
        OperationKind::ChangeCommits,
        OperationKind::CustomMetadata,
        OperationKind::TestArchive,
        OperationKind::ListArchive,
        OperationKind::ExtractArchive,
    ] {
        let context = egui::Context::default();
        let mut app = ZargApp {
            operation: form(kind, input.to_str().unwrap()),
            ..Default::default()
        };
        app.operation.input_paths = vec![directory.path().to_owned(), input.clone()];
        app.operation.destination = directory.path().to_string_lossy().into_owned();
        app.operation.password_is_set = true;
        app.operation.password = "weak".into();
        app.operation.password_confirm = "different".into();
        app.operation.meta_items = vec![
            ("existing".into(), "old".into(), "value".into(), false),
            ("removed".into(), "old".into(), "value".into(), true),
        ];
        app.operation.meta_new = vec![("new".into(), "value".into())];
        run_frame(&context, |ui| app.render_operation_dialog(ui.ctx()));
        assert_eq!(app.operation.kind, Some(kind));
        assert!(!app.busy);
    }
}

#[test]
fn fields_cover_encryption_commit_range_and_details_states() {
    let context = egui::Context::default();
    let mut app = ZargApp::default();
    for action in 0..=3 {
        app.operation = form(OperationKind::ChangeCommits, "archive.zar");
        app.operation.transform_action = action;
        app.operation.password = "weak".into();
        app.operation.details_commit_id = "first".into();
        run_frame(&context, |ui| {
            app.render_operation_fields(ui, OperationKind::ChangeCommits);
        });
        assert_eq!(app.operation.transform_action, action);
    }
}

#[test]
fn change_commit_details_editors_expand_to_form_width_and_height() {
    for (width, height) in [(600.0, 320.0), (800.0, 720.0)] {
        let context = egui::Context::default();
        let mut app = ZargApp {
            operation: form(OperationKind::ChangeCommits, "archive.zar"),
            ..Default::default()
        };
        app.operation.transform_action = 3;
        app.operation.details_commit_id = "first".into();
        app.operation.commit_details.insert(
            "first".into(),
            (Some("release_1".into()), Some("Existing notes".into())),
        );
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                ..Default::default()
            },
            |ui| app.render_operation_fields(ui, OperationKind::ChangeCommits),
        );
        let name = context
            .read_response(egui::Id::unique("change-commit-details-name"))
            .expect("commit name editor response");
        let description = context
            .read_response(egui::Id::unique("change-commit-details-description"))
            .expect("commit description editor response");
        assert!(
            name.rect.width() > width * 0.7,
            "name editor should fill the row"
        );
        assert!(
            description.rect.width() > width * 0.85,
            "description editor should fill the form width"
        );
        assert!(description.rect.height() >= 120.0);
        assert!(description.rect.height() <= 190.0);
        output.drop_without_applying_deltas();
    }
}

#[test]
fn commit_combobox_options_expand_names_but_preserve_raw_commit_ids() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::JoinCommits, "archive.zar"),
        ..Default::default()
    };
    app.operation.commit_names = std::collections::BTreeMap::from([
        ("first".to_owned(), "release_1".to_owned()),
        ("last".to_owned(), "release_2".to_owned()),
    ]);

    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 300.0),
            )),
            ..Default::default()
        },
        |ui| app.render_operation_fields(ui, OperationKind::JoinCommits),
    );
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect_text(&shape.shape, &mut texts);
    }
    output.drop_without_applying_deltas();

    assert!(texts.iter().any(|text| text == "first release_1"));
    assert!(texts.iter().any(|text| text == "last release_2"));
    assert_eq!(app.operation.from_id, "first");
    assert_eq!(app.operation.to_id, "last");
}

#[test]
fn join_form_prefills_details_from_the_selected_commit_range() {
    let mut app = ZargApp {
        operation: form(OperationKind::JoinCommits, "archive.zar"),
        ..Default::default()
    };
    app.operation.commit_names = std::collections::BTreeMap::from([
        ("first".to_owned(), "release_1".to_owned()),
        ("middle".to_owned(), "release_2".to_owned()),
    ]);
    app.operation.commit_descriptions = std::collections::BTreeMap::from([
        ("first".to_owned(), "First snapshot".to_owned()),
        ("middle".to_owned(), "Second snapshot".to_owned()),
        ("last".to_owned(), "Final snapshot".to_owned()),
    ]);

    app.operation.refresh_join_details_prefill();
    assert_eq!(app.operation.commit_name, "release_1");
    assert_eq!(
        app.operation.commit_description,
        "First snapshot\nSecond snapshot\nFinal snapshot"
    );

    app.operation.to_id = "middle".to_owned();
    app.operation.refresh_join_details_prefill();
    assert_eq!(
        app.operation.commit_description,
        "First snapshot\nSecond snapshot"
    );

    app.operation.commit_name = "manual_name".to_owned();
    app.operation.commit_description = "Manually edited".to_owned();
    app.operation.to_id = "last".to_owned();
    app.operation.refresh_join_details_prefill();
    assert_eq!(app.operation.commit_name, "manual_name");
    assert_eq!(app.operation.commit_description, "Manually edited");

    let output = egui::Context::default().run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 500.0),
            )),
            ..Default::default()
        },
        |ui| app.render_operation_fields(ui, OperationKind::JoinCommits),
    );
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect_text(&shape.shape, &mut texts);
    }
    output.drop_without_applying_deltas();
    assert!(texts.iter().any(|text| text == "Commit name"));
    assert!(texts.iter().any(|text| text == "Description"));
    let compression = texts
        .iter()
        .position(|text| text == "Compression level")
        .unwrap();
    let name = texts.iter().position(|text| text == "Commit name").unwrap();
    let description = texts.iter().position(|text| text == "Description").unwrap();
    assert!(compression < name && name < description);
}

#[test]
fn extract_tabs_render_requested_fields_without_nested_sections() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::ExtractArchive, "archive.zar"),
        ..Default::default()
    };
    app.operation.extract_has_encrypted_commits = true;
    for (tab, labels) in [
        (
            ExtractTab::General,
            &[
                "Destination:",
                "First commit",
                "Last commit",
                "Case collision policy",
                "Existing file policy",
            ][..],
        ),
        (
            ExtractTab::Advanced,
            &[
                "Dry run",
                "Restore metadata",
                "Restore symbolic links",
                "Restore device nodes",
                "Skip top-level folder (extract its contents directly)",
                "Skip validation of unselected frames",
            ][..],
        ),
        (ExtractTab::Encryption, &["Unlock encrypted archive"][..]),
        (
            ExtractTab::Filter,
            &[
                "Include files",
                "Exclude files",
                "Include folders",
                "Exclude folders",
            ][..],
        ),
    ] {
        app.operation.extract_tab = tab;
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                ..Default::default()
            },
            |ui| app.render_extract_tab_contents(ui),
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
        for label in labels {
            assert!(texts.iter().any(|text| text == label), "{tab:?}: {label}");
        }
    }
}

#[test]
fn extract_first_commit_selector_changes_range_and_can_restore_full_history() {
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    std::fs::write(&archive, b"archive").unwrap();
    let mut app = ZargApp {
        operation: form(OperationKind::ExtractArchive, archive.to_str().unwrap()),
        ..Default::default()
    };
    app.operation.destination = directory.path().to_string_lossy().into_owned();
    app.operation
        .commit_names
        .insert("middle".into(), "named".into());
    let context = egui::Context::default();
    let frame = |app: &mut ZargApp, events: Vec<egui::Event>| {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.render_extract_tab_contents(ui),
        );
        let mut text = Vec::new();
        for shape in &output.shapes {
            collect_text_positions(&shape.shape, &mut text);
        }
        output.drop_without_applying_deltas();
        text
    };
    let click = |app: &mut ZargApp, position: egui::Pos2| {
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };
    frame(&mut app, vec![]);
    let labels = frame(&mut app, vec![]);
    let first_label = labels
        .iter()
        .find(|(text, _)| text == "First commit")
        .unwrap()
        .1;
    let last_label = labels
        .iter()
        .find(|(text, _)| text == "Last commit")
        .unwrap()
        .1;
    assert!(first_label.y < last_label.y);
    let first = labels.iter().find(|(text, _)| text == "first").unwrap().1;
    click(&mut app, first);
    let options = frame(&mut app, vec![]);
    let middle = options
        .iter()
        .find(|(text, _)| text == "middle named")
        .unwrap()
        .1;
    click(&mut app, middle);
    assert_eq!(app.operation.first_commit, "middle");
    assert!(action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation.to = "first".into();
    assert!(!action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation.to = "last".into();
    let selected = frame(&mut app, vec![])
        .iter()
        .find(|(text, _)| text == "middle named")
        .unwrap()
        .1;
    click(&mut app, selected);
    let options = frame(&mut app, vec![]);
    let first_option = options
        .iter()
        .find(|(text, position)| text == "first" && position.y > first.y)
        .unwrap()
        .1;
    click(&mut app, first_option);
    assert!(app.operation.first_commit.is_empty());

    let first = frame(&mut app, vec![])
        .iter()
        .find(|(text, _)| text == "first")
        .unwrap()
        .1;
    click(&mut app, first);
    let pattern = frame(&mut app, vec![])
        .iter()
        .find(|(text, _)| text == "Pattern")
        .unwrap()
        .1;
    click(&mut app, pattern);
    assert_eq!(app.operation.commit_pattern.as_deref(), Some("*"));
    let labels = frame(&mut app, vec![]);
    assert!(
        labels
            .iter()
            .any(|(label, _)| label == "Commit name pattern")
    );
    assert!(!labels.iter().any(|(label, _)| label == "Last commit"));
    app.operation.commit_pattern = Some(String::new());
    assert!(!action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation.commit_pattern = Some("[".into());
    assert!(!action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation.commit_pattern = Some("named*".into());
    assert!(action_enabled(&mut app, OperationKind::ExtractArchive));
    let pattern = frame(&mut app, vec![])
        .iter()
        .find(|(text, _)| text == "Pattern")
        .unwrap()
        .1;
    click(&mut app, pattern);
    let first_option = frame(&mut app, vec![])
        .iter()
        .find(|(text, _)| text == "first")
        .unwrap()
        .1;
    click(&mut app, first_option);
    assert!(app.operation.commit_pattern.is_none());
}

#[test]
fn extract_first_commit_row_precedes_last_at_supported_scales_and_themes() {
    for dark in [false, true] {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let context = egui::Context::default();
            context.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            context.set_zoom_factor(scale);
            let mut app = ZargApp {
                operation: form(OperationKind::ExtractArchive, "archive.zar"),
                ..Default::default()
            };
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| app.render_extract_tab_contents(ui),
            );
            let mut text = Vec::new();
            for shape in &output.shapes {
                collect_text_positions(&shape.shape, &mut text);
            }
            output.drop_without_applying_deltas();
            let first = text
                .iter()
                .find(|(label, _)| label == "First commit")
                .unwrap()
                .1;
            let last = text
                .iter()
                .find(|(label, _)| label == "Last commit")
                .unwrap()
                .1;
            let first_value = text.iter().find(|(label, _)| label == "first").unwrap().1;
            let last_value = text.iter().find(|(label, _)| label == "last").unwrap().1;
            assert!(first.y < last.y, "dark={dark}, scale={scale}");
            assert!(
                (first.y - first_value.y).abs() < 5.0,
                "dark={dark}, scale={scale}"
            );
            assert!(
                (last.y - last_value.y).abs() < 5.0,
                "dark={dark}, scale={scale}"
            );
            app.operation.commit_pattern = Some("build*".into());
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| app.render_extract_tab_contents(ui),
            );
            let mut text = Vec::new();
            for shape in &output.shapes {
                collect_text_positions(&shape.shape, &mut text);
            }
            output.drop_without_applying_deltas();
            let first = text
                .iter()
                .find(|(label, _)| label == "First commit")
                .unwrap()
                .1;
            let pattern = text
                .iter()
                .find(|(label, _)| label == "Commit name pattern")
                .unwrap()
                .1;
            let field = text.iter().find(|(label, _)| label == "build*").unwrap().1;
            assert!(
                first.y < pattern.y && (pattern.y - field.y).abs() < 5.0,
                "dark={dark}, scale={scale}"
            );
        }
    }
}

#[test]
fn extract_tabs_preserve_options_and_password() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::ExtractArchive, "archive.zar"),
        ..Default::default()
    };
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 700.0));

    fn frame(
        context: &egui::Context,
        app: &mut ZargApp,
        screen: egui::Rect,
        events: Vec<egui::Event>,
    ) -> (Vec<egui::Rect>, Vec<egui::Rect>, bool) {
        let mut result = None;
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let tabs = app
                        .render_extract_tabs(ui)
                        .into_iter()
                        .map(|r| r.rect)
                        .collect();
                    let (fields, password_visible) = match app.operation.extract_tab {
                        ExtractTab::Advanced => (
                            app.render_extract_advanced(ui)
                                .into_iter()
                                .map(|r| r.rect)
                                .collect(),
                            false,
                        ),
                        ExtractTab::Encryption => {
                            let (unlock, password) = app.render_extract_encryption(ui);
                            (vec![unlock.rect], password.is_some())
                        }
                        _ => {
                            app.render_extract_tab_contents(ui);
                            (Vec::new(), false)
                        }
                    };
                    result = Some((tabs, fields, password_visible));
                },
            )
            .drop_without_applying_deltas();
        result.unwrap()
    }

    fn click(context: &egui::Context, app: &mut ZargApp, screen: egui::Rect, pos: egui::Pos2) {
        for pressed in [true, false] {
            frame(
                context,
                app,
                screen,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    let (tabs, _, _) = frame(&context, &mut app, screen, vec![]);
    assert_eq!(tabs.len(), 3);
    app.operation.extract_has_encrypted_commits = true;
    let (tabs, _, _) = frame(&context, &mut app, screen, vec![]);
    assert_eq!(tabs.len(), 4);
    click(&context, &mut app, screen, tabs[1].center());
    assert_eq!(app.operation.extract_tab, ExtractTab::Advanced);
    for index in 0..6 {
        let (_, options, _) = frame(&context, &mut app, screen, vec![]);
        click(&context, &mut app, screen, options[index].center());
    }
    assert!(
        app.operation.dry_run
            && app.operation.metadata
            && app.operation.restore_symlinks
            && app.operation.restore_devices
            && app.operation.strip_top_level
            && app.operation.skip_unselected_frame_validation
    );
    let (tabs, _, _) = frame(&context, &mut app, screen, vec![]);
    click(&context, &mut app, screen, tabs[2].center());
    assert_eq!(app.operation.extract_tab, ExtractTab::Encryption);
    let (_, unlock, password_visible) = frame(&context, &mut app, screen, vec![]);
    assert!(!password_visible);
    click(&context, &mut app, screen, unlock[0].center());
    app.operation.password = "secret".to_owned();
    let (tabs, _, password_visible) = frame(&context, &mut app, screen, vec![]);
    assert!(password_visible);
    click(&context, &mut app, screen, tabs[3].center());
    assert_eq!(app.operation.extract_tab, ExtractTab::Filter);
    app.operation.include_files = "*.rs".into();
    let (tabs, _, _) = frame(&context, &mut app, screen, vec![]);
    click(&context, &mut app, screen, tabs[0].center());
    assert_eq!(app.operation.extract_tab, ExtractTab::General);
    assert_eq!(app.operation.include_files, "*.rs");
    assert!(app.operation.password_is_set);
    assert_eq!(app.operation.password, "secret");
    assert!(
        app.operation.dry_run
            && app.operation.metadata
            && app.operation.restore_symlinks
            && app.operation.restore_devices
            && app.operation.strip_top_level
            && app.operation.skip_unselected_frame_validation
    );
}

#[test]
fn extract_selection_checkbox_is_conditional_and_toggleable() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::ExtractArchive, "archive.zar"),
        ..Default::default()
    };
    let mut checkbox = None;
    run_frame(&context, |ui| {
        checkbox = app
            .render_extract_selection(ui)
            .map(|response| response.rect);
    });
    assert!(checkbox.is_none());

    app.operation
        .extract_selected_paths
        .insert("file.txt".into());
    run_frame(&context, |ui| {
        checkbox = app
            .render_extract_selection(ui)
            .map(|response| response.rect);
    });
    assert!(!app.operation.extract_selected_only);
    let position = checkbox.unwrap().center();
    for pressed in [true, false] {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 1400.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    app.render_extract_selection(ui);
                },
            )
            .drop_without_applying_deltas();
    }
    assert!(app.operation.extract_selected_only);
}

#[test]
fn fields_cover_join_and_undo_ranges() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::JoinCommits, "archive.zar"),
        ..Default::default()
    };
    app.operation.from_id = "last".into();
    app.operation.to_id = "first".into();
    run_frame(&context, |ui| {
        app.render_operation_fields(ui, OperationKind::JoinCommits);
    });
    assert_eq!(app.operation.to_id, "last");

    app.operation = form(OperationKind::RemoveCommits, "archive.zar");
    app.operation.from_id = "last".into();
    app.operation.to_id = "first".into();
    run_frame(&context, |ui| {
        app.render_operation_fields(ui, OperationKind::RemoveCommits);
    });
    assert_eq!(app.operation.to_id, "last");

    app.operation = form(OperationKind::UndoCommits, "archive.zar");
    for _ in 0..2 {
        app.rewrite_snapshots.push(RewriteSnapshot {
            directory: tempfile::tempdir().unwrap(),
            dirty: true,
            password: None,
            passwords: BTreeMap::new(),
        });
    }
    app.operation.undo_commits = 100;
    run_frame(&context, |ui| {
        app.render_operation_fields(ui, OperationKind::UndoCommits);
    });
    assert_eq!(app.operation.undo_commits, 2);
    app.rewrite_snapshots.clear();
    run_frame(&context, |ui| {
        app.render_operation_fields(ui, OperationKind::UndoCommits);
    });
    assert_eq!(app.operation.undo_commits, 1);
}

#[test]
fn creation_options_preserve_filter_and_encryption_values() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::NewArchive, ""),
        ..Default::default()
    };
    app.operation.include_files = "*.rs".into();
    app.operation.exclude_files = "*.tmp".into();
    app.operation.include_folders = "src/**".into();
    app.operation.exclude_folders = "target/**".into();
    for (enabled, password, confirmation) in [
        (false, "", ""),
        (true, "weak", "different"),
        (true, "GoodPassword9!", "GoodPassword9!"),
    ] {
        app.operation.password_is_set = enabled;
        app.operation.password = password.into();
        app.operation.password_confirm = confirmation.into();
        for tab in NewArchiveTab::ALL {
            app.operation.new_archive_tab = tab;
            run_frame(&context, |ui| app.render_new_archive_tab_contents(ui));
        }
        assert_eq!(app.operation.password_is_set, enabled);
        assert_eq!(app.operation.password, password);
        assert_eq!(app.operation.password_confirm, confirmation);
    }
    assert_eq!(app.operation.include_files, "*.rs");
    assert_eq!(app.operation.exclude_files, "*.tmp");
    assert_eq!(app.operation.include_folders, "src/**");
    assert_eq!(app.operation.exclude_folders, "target/**");

    app.operation.kind = Some(OperationKind::AddToArchive);
    app.operation.filelists.push("filters.txt".into());
    run_frame(&context, |ui| {
        app.render_compression_options(ui);
        app.render_encryption_options(ui);
        app.render_filter_fields_contents(ui);
    });
    assert_eq!(app.operation.filelists, [PathBuf::from("filters.txt")]);
    app.operation.kind = Some(OperationKind::ListArchive);
    run_frame(&context, |ui| app.render_filter_fields_contents(ui));
}

#[test]
fn new_archive_advanced_scroll_area_spans_available_width() {
    let context = egui::Context::default();
    context.all_styles_mut(|style| style.animation_time = 0.0);
    let mut app = ZargApp {
        operation: form(OperationKind::NewArchive, ""),
        ..Default::default()
    };
    app.operation.new_archive_tab = NewArchiveTab::Advanced;

    for (width, height) in [(500.0, 100.0), (700.0, 100.0), (500.0, 400.0)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        for frame in 0..3 {
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        let right = ui.available_rect_before_wrap().right();
                        let output = app.render_new_archive_scroll_area(ui);
                        if height == 100.0 {
                            assert!(output.content_size.y > output.inner_rect.height());
                            if frame == 2 {
                                let scrollbar = ui.ctx().read_response(output.id.with(1)).unwrap();
                                let expected = right - ui.spacing().scroll.bar_outer_margin;
                                assert!(
                                    (scrollbar.rect.right() - expected).abs() <= 1.0,
                                    "scrollbar ends at {}, expected {expected}",
                                    scrollbar.rect.right()
                                );
                            }
                        }
                        assert!(
                            (ui.min_rect().right() - right).abs() <= 1.0,
                            "scroll area ends at {}, expected {right}",
                            ui.min_rect().right()
                        );
                    },
                )
                .drop_without_applying_deltas();
        }
    }
}

#[test]
fn new_archive_tabs_switch_and_preserve_values_and_validation() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::NewArchive, ""),
        ..Default::default()
    };
    app.operation.compression_level = "9".into();
    app.operation.metadata = true;
    app.operation.dates = true;
    app.operation.special_files = true;
    app.operation.strict = true;
    app.operation.verbose = true;
    app.operation.save_user = true;
    app.operation.include_files = "*.rs".into();
    app.operation.commit_name = "release_1".into();
    app.operation.commit_description = "Notes".into();
    app.operation.password_is_set = true;
    app.operation.password = "secret".into();
    app.operation.password_confirm = "different".into();

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 700.0));
    for (index, expected) in [
        (1, NewArchiveTab::Metadata),
        (2, NewArchiveTab::Advanced),
        (3, NewArchiveTab::Encryption),
        (4, NewArchiveTab::Filters),
        (0, NewArchiveTab::General),
    ] {
        let mut position = egui::Pos2::ZERO;
        for frame in 0..4 {
            let events = if frame < 2 {
                Vec::new()
            } else {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        position = app.render_new_archive_tabs(ui)[index].rect.center();
                        app.render_new_archive_tab_contents(ui);
                    },
                )
                .drop_without_applying_deltas();
        }
        assert_eq!(app.operation.new_archive_tab, expected);
        assert_eq!(app.operation.compression_level, "9");
        assert!(app.operation.metadata);
        assert!(app.operation.dates);
        assert!(app.operation.special_files);
        assert!(app.operation.strict);
        assert!(app.operation.verbose);
        assert!(app.operation.save_user);
        assert_eq!(app.operation.include_files, "*.rs");
        assert_eq!(app.operation.commit_name, "release_1");
        assert_eq!(app.operation.commit_description, "Notes");
        assert_eq!(app.operation.password, "secret");
        assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    }
    app.operation.password_confirm = "secret".into();
    assert!(action_enabled(&mut app, OperationKind::NewArchive));
    app.show_operation_now(OperationKind::NewArchive);
    assert_eq!(app.operation.new_archive_tab, NewArchiveTab::General);
}

#[test]
fn new_archive_metadata_limits_paste_and_validates_name() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::NewArchive, ""),
        ..Default::default()
    };
    app.operation.new_archive_tab = NewArchiveTab::Metadata;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 500.0));

    for (field, pasted, type_after_paste) in [
        ("new-archive-commit-name", "a".repeat(80), true),
        (
            "new-archive-commit-description",
            (0..8)
                .map(|_| "é".repeat(128))
                .collect::<Vec<_>>()
                .join("\n"),
            false,
        ),
    ] {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    app.render_new_archive_tab_contents(ui);
                    ui.memory_mut(|memory| memory.request_focus(egui::Id::unique(field)));
                },
            )
            .drop_without_applying_deltas();
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::Paste(pasted.clone())],
                    ..Default::default()
                },
                |ui| app.render_new_archive_tab_contents(ui),
            )
            .drop_without_applying_deltas();
        if type_after_paste {
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![egui::Event::Text("x".into())],
                        ..Default::default()
                    },
                    |ui| app.render_new_archive_tab_contents(ui),
                )
                .drop_without_applying_deltas();
        }
    }

    assert_eq!(app.operation.commit_name, "a".repeat(64));
    assert_eq!(
        app.operation.commit_description,
        (0..8)
            .map(|_| "é".repeat(128))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.commit_description = "é".repeat(129);
    assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.commit_description = (0..9).map(|_| "x").collect::<Vec<_>>().join("\n");
    assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.commit_description = "Valid description".into();
    app.operation.commit_name = "not valid".into();
    assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.commit_name.clear();
    assert!(action_enabled(&mut app, OperationKind::NewArchive));
}

#[test]
fn new_archive_metadata_counters_and_editor_fill_available_space() {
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

    for (dark, scale, size) in [
        (false, 1.0, [500.0, 300.0]),
        (true, 2.0, [1000.0, 600.0]),
        (false, 1.25, [700.0, 500.0]),
    ] {
        let context = egui::Context::default();
        context.set_visuals(if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        context.set_zoom_factor(scale);
        let mut app = ZargApp {
            operation: form(OperationKind::NewArchive, ""),
            ..Default::default()
        };
        app.operation.new_archive_tab = NewArchiveTab::Metadata;
        app.operation.commit_name = "backup".into();
        app.operation.commit_description = "é".repeat(12);
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0], size[1]),
                )),
                ..Default::default()
            },
            |ui| {
                let available = ui.available_rect_before_wrap();
                app.render_new_archive_tab_contents(ui);
                let editor = ui
                    .ctx()
                    .read_response(egui::Id::unique("new-archive-commit-description"))
                    .unwrap();
                assert!((editor.rect.right() - available.right()).abs() < 1.0);
                assert!((editor.rect.bottom() - available.bottom()).abs() < 1.0);
            },
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
        assert!(texts.iter().any(|text| text == "58 remaining"));
        assert!(
            texts
                .iter()
                .any(|text| text == "Up to 8 lines; 128 characters per line")
        );
    }
}

#[test]
fn add_archive_unlock_tab_and_rows_follow_encrypted_commits() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, "archive.zar"),
        ..Default::default()
    };
    run_frame(&context, |ui| {
        assert_eq!(app.render_add_archive_tabs(ui).len(), 6)
    });
    app.operation.input_paths.push("input".into());
    app.operation.commit_unlocks = vec![
        CommitUnlock {
            id: 1u32.to_le_bytes(),
            ..Default::default()
        },
        CommitUnlock {
            id: 2u32.to_le_bytes(),
            ..Default::default()
        },
    ];
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 400.0));
    let mut checkbox = egui::Pos2::ZERO;
    for frame in 0..4 {
        let events = if frame < 2 {
            vec![]
        } else {
            vec![
                egui::Event::PointerMoved(checkbox),
                egui::Event::PointerButton {
                    pos: checkbox,
                    button: egui::PointerButton::Primary,
                    pressed: frame == 2,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(app.render_add_archive_tabs(ui).len(), 7);
                    let rows = app.render_add_archive_unlock(ui);
                    assert_eq!(rows.len(), 2);
                    checkbox = rows[0].0.rect.center();
                    assert!(rows[0].1.rect.right() < rows[0].2.rect.left());
                    assert!(rows[0].2.rect.top() < rows[1].2.rect.top());
                },
            )
            .drop_without_applying_deltas();
    }
    assert!(app.operation.commit_unlocks[0].selected);
    assert!(!app.operation.commit_unlocks[1].selected);
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.commit_unlocks[0].password = "first".into();
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
    let passwords = app.operation.unlock_passwords().unwrap();
    assert_eq!(
        passwords.password_for(&1u32.to_le_bytes()),
        Some(b"first".as_slice())
    );
    assert_eq!(passwords.password_for(&2u32.to_le_bytes()), None);
}

#[test]
fn add_archive_tabs_switch_and_preserve_values() {
    let context = egui::Context::default();
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    operations::create_archive(archive.to_str().unwrap(), &[]).unwrap();
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, "archive.zar"),
        ..Default::default()
    };
    app.operation.input_paths.push("input.txt".into());
    app.operation.compression_level = "9".into();
    app.operation.metadata = true;
    app.operation.dates = true;
    app.operation.special_files = true;
    app.operation.strict = true;
    app.operation.verbose = true;
    app.operation.include_files = "*.rs".into();
    app.operation.commit_name = "addition".into();
    app.operation.commit_description = "Added files".into();
    app.operation.commit_unlocks.push(CommitUnlock {
        id: 1u32.to_le_bytes(),
        selected: true,
        password: "old".into(),
    });
    app.operation.password_is_set = true;
    app.operation.password = "new".into();
    app.operation.password_confirm = "different".into();

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 700.0));
    for (index, expected) in AddArchiveTab::ALL
        .into_iter()
        .enumerate()
        .skip(1)
        .chain([(0, AddArchiveTab::Files)])
    {
        let mut position = egui::Pos2::ZERO;
        for frame in 0..4 {
            let events = if frame < 2 {
                Vec::new()
            } else {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        position = app.render_add_archive_tabs(ui)[index].rect.center();
                        app.render_add_archive_tab_contents(ui);
                    },
                )
                .drop_without_applying_deltas();
        }
        assert_eq!(app.operation.add_archive_tab, expected);
        assert_eq!(app.operation.input_paths, [PathBuf::from("input.txt")]);
        assert_eq!(app.operation.compression_level, "9");
        assert!(app.operation.metadata);
        assert!(app.operation.dates);
        assert!(app.operation.special_files);
        assert!(app.operation.strict);
        assert!(app.operation.verbose);
        assert_eq!(app.operation.include_files, "*.rs");
        assert_eq!(app.operation.commit_name, "addition");
        assert_eq!(app.operation.commit_description, "Added files");
        assert_eq!(app.operation.commit_unlocks[0].password, "old");
        assert_eq!(app.operation.password, "new");
        assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    }
    app.operation.password_confirm = "new".into();
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
    app.close_operation();
    app.archive = archive.to_string_lossy().into_owned();
    app.show_operation_now(OperationKind::AddToArchive);
    assert_eq!(app.operation.add_archive_tab, AddArchiveTab::Files);
    assert_eq!(app.operation.compression_level, "9");
    assert!(app.operation.commit_name.is_empty());
    assert!(app.operation.commit_description.is_empty());
    assert!(
        app.operation.metadata
            && app.operation.dates
            && app.operation.special_files
            && app.operation.strict
            && app.operation.verbose
    );
}

#[test]
fn add_archive_metadata_limits_paste_and_disables_invalid_names() {
    let context = egui::Context::default();
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, "archive.zar"),
        ..Default::default()
    };
    app.operation.input_paths.push("input".into());
    app.operation.add_archive_tab = AddArchiveTab::Metadata;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 500.0));
    for (field, pasted, type_after_paste) in [
        ("new-archive-commit-name", "a".repeat(80), true),
        (
            "new-archive-commit-description",
            (0..8)
                .map(|_| "é".repeat(128))
                .collect::<Vec<_>>()
                .join("\n"),
            false,
        ),
    ] {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    app.render_add_archive_tab_contents(ui);
                    ui.memory_mut(|memory| memory.request_focus(egui::Id::unique(field)));
                },
            )
            .drop_without_applying_deltas();
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::Paste(pasted.clone())],
                    ..Default::default()
                },
                |ui| app.render_add_archive_tab_contents(ui),
            )
            .drop_without_applying_deltas();
        if type_after_paste {
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![egui::Event::Text("x".into())],
                        ..Default::default()
                    },
                    |ui| app.render_add_archive_tab_contents(ui),
                )
                .drop_without_applying_deltas();
        }
    }
    assert_eq!(app.operation.commit_name, "a".repeat(64));
    assert_eq!(
        app.operation.commit_description,
        (0..8)
            .map(|_| "é".repeat(128))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.commit_description = "é".repeat(129);
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.commit_description = (0..9).map(|_| "x").collect::<Vec<_>>().join("\n");
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.commit_description = "Valid description".into();
    app.operation.commit_name = "invalid name".into();
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.add_archive_tab = AddArchiveTab::Files;
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.commit_name.clear();
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
}

#[test]
fn add_archive_files_list_fills_space_and_buttons_work() {
    for height in [360.0, 600.0] {
        let context = egui::Context::default();
        let mut app = ZargApp {
            operation: form(OperationKind::AddToArchive, "archive.zar"),
            ..Default::default()
        };
        app.operation.input_paths = (0..30)
            .map(|i| PathBuf::from(format!("file-{i}.txt")))
            .collect();
        app.operation
            .selected_input_paths
            .insert(PathBuf::from("file-0.txt"));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, height));
        let mut position = egui::Pos2::ZERO;
        for frame in 0..4 {
            let events = if frame < 2 {
                Vec::new()
            } else {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let available = ui.available_rect_before_wrap();
                            let (list, buttons) = app.render_add_archive_files(ui);
                            assert!((list.top() - available.top()).abs() < 1.0);
                            assert!((buttons[0].rect.bottom() - available.bottom()).abs() < 2.0);
                            assert!(list.bottom() <= buttons[0].rect.top());
                            assert!(list.height() > height - 60.0);
                            position = buttons[1].rect.center();
                        });
                    },
                )
                .drop_without_applying_deltas();
        }
        assert_eq!(app.operation.input_paths.len(), 29);
        assert!(
            !app.operation
                .input_paths
                .contains(&PathBuf::from("file-0.txt"))
        );
        assert!(app.operation.selected_input_paths.is_empty());
        for frame in 0..4 {
            let events = if frame < 2 {
                Vec::new()
            } else {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let (_, buttons) = app.render_add_archive_files(ui);
                            assert!(!buttons[1].enabled());
                            position = buttons[2].rect.center();
                        });
                    },
                )
                .drop_without_applying_deltas();
        }
        assert!(app.operation.input_paths.is_empty());
        assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    }
}

fn action_enabled(app: &mut ZargApp, kind: OperationKind) -> bool {
    let context = egui::Context::default();
    let mut enabled = false;
    run_frame(&context, |ui| {
        enabled = app.render_operation_actions(ui, kind).unwrap().enabled();
    });
    enabled
}

#[test]
fn list_and_extract_disable_invalid_commit_ranges() {
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    std::fs::write(&archive, b"archive").unwrap();
    for kind in [OperationKind::ListArchive, OperationKind::ExtractArchive] {
        let mut app = ZargApp {
            operation: form(kind, archive.to_str().unwrap()),
            ..Default::default()
        };
        app.operation.destination = directory.path().to_string_lossy().into_owned();
        app.operation.commit_ids = vec!["first".into(), "second".into()];
        app.operation.first_commit = "second".into();
        app.operation.to = "first".into();
        assert!(!action_enabled(&mut app, kind));
        app.operation.to = "second".into();
        assert!(action_enabled(&mut app, kind));
        app.operation.to.clear();
        assert!(action_enabled(&mut app, kind));
    }
}

#[test]
fn undo_action_allows_a_staged_rewrite_with_one_commit() {
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    std::fs::write(&archive, b"archive").unwrap();
    let mut app = ZargApp {
        operation: form(OperationKind::UndoCommits, archive.to_str().unwrap()),
        read_archive: archive.to_string_lossy().into_owned(),
        has_unsaved_changes: true,
        ..Default::default()
    };
    app.operation.commit_ids = vec!["first".into()];
    app.rewrite_snapshots.push(RewriteSnapshot {
        directory: tempfile::tempdir().unwrap(),
        dirty: false,
        password: None,
        passwords: BTreeMap::new(),
    });
    app.operation.undo_commits = 1;
    assert!(action_enabled(&mut app, OperationKind::UndoCommits));
    app.operation.undo_commits = 2;
    assert!(!action_enabled(&mut app, OperationKind::UndoCommits));
    app.operation.undo_commits = 3;
    assert!(!action_enabled(&mut app, OperationKind::UndoCommits));
}

#[test]
fn action_buttons_validate_inputs_and_passwords() {
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    std::fs::write(&archive, b"archive").unwrap();
    let archive = archive.to_str().unwrap();
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, archive),
        ..Default::default()
    };
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.input_paths.push("input".into());
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.password = "secret".into();
    app.operation.password_confirm = "different".into();
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.password.clear();
    app.operation.password_confirm.clear();
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.password_is_set = true;
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.password = "secret".into();
    app.operation.password_confirm = "different".into();
    assert!(!action_enabled(&mut app, OperationKind::AddToArchive));
    app.operation.password_confirm = "secret".into();
    assert!(action_enabled(&mut app, OperationKind::AddToArchive));

    app.operation = form(OperationKind::ExtractArchive, archive);
    app.operation.destination = directory.path().to_string_lossy().into_owned();
    assert!(action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation.destination.clear();
    assert!(!action_enabled(&mut app, OperationKind::ExtractArchive));
    app.operation = form(OperationKind::TestArchive, archive);
    assert!(action_enabled(&mut app, OperationKind::TestArchive));
    app.operation.archive.clear();
    assert!(!action_enabled(&mut app, OperationKind::TestArchive));

    app.operation = form(OperationKind::CustomMetadata, archive);
    assert!(!action_enabled(&mut app, OperationKind::CustomMetadata));
    app.operation.meta_new.push(("key".into(), "value".into()));
    assert!(action_enabled(&mut app, OperationKind::CustomMetadata));
    app.operation = form(OperationKind::UndoCommits, archive);
    app.operation.undo_commits = 1;
    assert!(!action_enabled(&mut app, OperationKind::UndoCommits));
    app.operation.undo_commits = 3;
    assert!(!action_enabled(&mut app, OperationKind::UndoCommits));

    app.operation = form(OperationKind::RemoveCommits, archive);
    assert!(!action_enabled(&mut app, OperationKind::RemoveCommits));
    app.operation.to_id = "middle".into();
    assert!(action_enabled(&mut app, OperationKind::RemoveCommits));
    app.operation.from_id = "last".into();
    assert!(!action_enabled(&mut app, OperationKind::RemoveCommits));
    app.operation = form(OperationKind::JoinCommits, archive);
    assert!(action_enabled(&mut app, OperationKind::JoinCommits));
    app.operation.to_id = "first".into();
    assert!(!action_enabled(&mut app, OperationKind::JoinCommits));
    app.operation = form(OperationKind::ChangeCommits, archive);
    assert!(!action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.transform_action = 3;
    app.operation.details_commit_id = "first".into();
    app.operation.commit_details = BTreeMap::from([("first".into(), (None, None))]);
    assert!(!action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.commit_name = "release_1".into();
    assert!(action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.commit_name = "not valid".into();
    assert!(!action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.transform_action = 0;
    app.operation.password = "secret".into();
    app.operation.password_confirm = "secret".into();
    assert!(action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.transform_action = 1;
    app.operation.transform_strict = true;
    assert!(!action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation.existing_password = "old".into();
    assert!(action_enabled(&mut app, OperationKind::ChangeCommits));
    app.operation = form(OperationKind::NewArchive, "");
    assert!(action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.password = "secret".into();
    app.operation.password_confirm = "different".into();
    assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.password_confirm = "secret".into();
    assert!(action_enabled(&mut app, OperationKind::NewArchive));
    app.operation.password_is_set = true;
    app.operation.password.clear();
    app.operation.password_confirm.clear();
    assert!(!action_enabled(&mut app, OperationKind::NewArchive));
    app.operation = form(OperationKind::ListArchive, archive);
    assert!(action_enabled(&mut app, OperationKind::ListArchive));
    let context = egui::Context::default();
    run_frame(&context, |ui| {
        assert!(
            app.render_operation_actions(ui, OperationKind::RemoveEntries)
                .is_none()
        );
    });
}

#[test]
fn commit_details_worker_updates_selected_commit_without_changing_its_id_or_contents() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("contents.txt");
    let archive = directory.path().join("archive.zar");
    std::fs::write(&input, b"unchanged file contents").unwrap();
    operations::create_archive(archive.to_str().unwrap(), &[input]).unwrap();
    let before = operations::info_archive(archive.to_str().unwrap(), false).unwrap();
    let commit_id = format!("{:08x}", u32::from_le_bytes(before[0].id));

    let mut edit = form(OperationKind::ChangeCommits, archive.to_str().unwrap());
    edit.transform_action = 3;
    edit.commit_ids = vec![commit_id.clone()];
    edit.details_commit_id = commit_id.clone();
    edit.commit_details = commit_details(&before);
    edit.commit_name = "release_1".into();
    edit.commit_description = "Metadata only".into();
    let (events, _event_rx) = mpsc::channel();
    let (_answers, answer_rx) = mpsc::channel();
    let progress = UiProgress {
        events: events.clone(),
        answers: Arc::new(Mutex::new(answer_rx)),
        cancellation: None,
        limit_status_updates: false,
        last_status_update: Mutex::new(None),
    };
    let job = build_job(
        OperationKind::ChangeCommits,
        edit,
        events,
        progress,
        None,
        ExtractionChecksum::Always,
    )
    .unwrap();
    job().unwrap();

    let after = operations::info_archive(archive.to_str().unwrap(), false).unwrap();
    assert_eq!(after[0].id, before[0].id);
    assert_eq!(after[0].name.as_deref(), Some("release_1"));
    assert_eq!(after[0].description.as_deref(), Some("Metadata only"));
    let contents = operations::list_archive(archive.to_str().unwrap(), None, None).unwrap();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents.iter().next().unwrap().0.as_str(), "contents.txt");
}

#[test]
fn cancel_button_remembers_add_settings_without_inputs_or_password() {
    let context = egui::Context::default();
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    operations::create_archive(archive.to_str().unwrap(), &[]).unwrap();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 360.0));
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, "archive.zar"),
        ..Default::default()
    };
    app.operation.compression_level = "7".into();
    app.operation.input_paths.push("input".into());
    app.operation.password = "secret".into();
    let mut cancel_position = egui::Pos2::ZERO;
    for frame in 0..4 {
        let events = if frame < 2 {
            Vec::new()
        } else {
            vec![
                egui::Event::PointerMoved(cancel_position),
                egui::Event::PointerButton {
                    pos: cancel_position,
                    button: egui::PointerButton::Primary,
                    pressed: frame == 2,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        context
            .run_ui(input, |ui| {
                egui::Panel::bottom("operation-actions")
                    .default_size(ui.spacing().interact_size.y.max(16.0) + 24.0)
                    .show(ui, |ui| {
                        let right = ui.max_rect().right();
                        let response = app
                            .render_operation_actions(ui, OperationKind::AddToArchive)
                            .unwrap();
                        cancel_position = egui::pos2(
                            (right + response.rect.right()) / 2.0,
                            response.rect.center().y,
                        );
                    });
            })
            .drop_without_applying_deltas();
    }
    assert!(app.operation.kind.is_none(), "Cancel was not clicked");
    app.archive = archive.to_string_lossy().into_owned();
    app.show_operation_now(OperationKind::AddToArchive);
    assert_eq!(app.operation.compression_level, "7");
    assert!(app.operation.input_paths.is_empty());
    assert!(app.operation.password.is_empty());
}

#[test]
fn closing_operation_viewport_remembers_add_settings() {
    let context = egui::Context::default();
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("archive.zar");
    operations::create_archive(archive.to_str().unwrap(), &[]).unwrap();
    let mut app = ZargApp {
        operation: form(OperationKind::AddToArchive, "archive.zar"),
        ..Default::default()
    };
    app.operation.compression_level = "5".into();
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 1000.0),
        )),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    context
        .run_ui(input, |ui| app.render_operation_dialog(ui.ctx()))
        .drop_without_applying_deltas();
    assert!(app.operation.kind.is_none());
    app.archive = archive.to_string_lossy().into_owned();
    app.show_operation_now(OperationKind::AddToArchive);
    assert_eq!(app.operation.compression_level, "5");
}
