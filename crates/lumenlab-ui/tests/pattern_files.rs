//! Patterns from files in the panels. Apart from the other tests, as all that run together share one
//! list of these patterns.

mod common;

use common::{click, open_workspace, place};
use gpui_kit::TestAppContext;
use lumenlab_core::{FilePattern, GeneratorType, add_file_pattern};
use lumenlab_ui::{PatternFileRow, PatternFileState, PatternFilesView, UiCommand};

/// A file in the Pattern files panel, and its pattern in Source and Looks.
#[gpui_kit::test]
fn a_pattern_from_a_file_is_in_the_panels(cx: &mut TestAppContext) {
    let text = r#"/*{"lumenPattern": 1, "id": "00000000000b0001", "name": "Test Rings",
        "faders": [{"name": "Tilt", "default": 20}], "looks": [{"name": "Calm Rings"}]}*/
        fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(p, 0.0); }"#;
    let pattern = add_file_pattern(FilePattern::read(text).unwrap());
    let kind = GeneratorType::File(pattern.id);
    let (store, window) = open_workspace(cx, 1440.0, 900.0);
    let commands = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = std::rc::Rc::clone(&commands);
    cx.update(|cx| {
        cx.subscribe(&store, move |_, command: &UiCommand, _| {
            seen.borrow_mut().push(command.clone());
        })
        .detach();
        store.update(cx, |s, cx| {
            s.pattern_files = PatternFilesView {
                rows: vec![PatternFileRow {
                    path: "rings".into(),
                    name: "Test Rings".into(),
                    author: "Somebody".into(),
                    state: PatternFileState::Off,
                    note: None,
                }],
                adding: None,
                problem: Some("It was not added".into()),
            };
            cx.notify();
        });
    });
    click(cx, window, "gen-file-00000000000b0001");
    let generator = cx.update(|cx| store.read(cx).state.generator);
    assert_eq!((generator.generator_type, generator.own[0]), (kind, 20.0));
    place(cx, window, "param-generator.own1").unwrap();
    assert!(place(cx, window, "param-generator.own2").is_none());
    place(cx, window, "file-look-00000000000b0001-0").unwrap();

    click(cx, window, "source-files-btn");
    for id in [
        "pattern-add-btn",
        "pattern-problem-close",
        "pattern-on-0",
        "pattern-show-0",
    ] {
        click(cx, window, id);
    }
    let path = || std::path::PathBuf::from("rings");
    let expected = [
        UiCommand::PickPatternFile,
        UiCommand::ClosePatternProblem,
        UiCommand::TurnOnPatternFile(path()),
        UiCommand::ShowPatternFile(path()),
    ];
    assert_eq!(commands.take(), expected);
    // Only the second click removes it.
    click(cx, window, "pattern-remove-0");
    assert!(commands.borrow().is_empty());
    click(cx, window, "pattern-remove-0");
    assert_eq!(commands.take(), [UiCommand::RemovePatternFile(path())]);
}
