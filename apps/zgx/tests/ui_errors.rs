use std::path::PathBuf;

use zgx_script::{ScriptHost, Value, testing::TestApp};

fn ui_dir() -> PathBuf {
    std::env::var_os("ZERON_ZGX_TEST_UI")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"))
}

fn mount_fixture() -> TestApp {
    let app = TestApp::new(|runtime| {
        let host = ScriptHost::new(runtime, ui_dir().join("ui_errors_fixture.luau"));
        host.window_size(runtime.signal((1000., 1400.)));
        host
    });
    app.ui.scene.borrow_mut().resize(1000., 1400.);
    app.frames(30);
    assert_eq!(app.error(), None, "ui_errors_fixture failed on mount");
    app
}

#[test]
fn tool_detail_short_truncated_execution_key_and_sparse_blob() {
    let mut app = mount_fixture();

    app.click(r#"role:button "Ran 8 commands · edited 1 file · 1 failed""#);
    app.frames(25);
    assert_eq!(app.error(), None, "activity group with duplicate and missing ids errored");

    app.click(r#"role:button "Ran 2 commands""#);
    app.frames(20);
    assert_eq!(app.error(), None, "second activity group errored");

    app.click(r#"role:button "Ran missing id""#);
    app.frames(15);
    assert_eq!(app.error(), None, "tool with missing id errored when opened");
    let tree = app.tree();
    assert!(tree.contains("no-id-ok"));
    assert!(
        !tree.contains("other-group-secret"),
        "missing-id tool expansion leaked across activity groups:\n{tree}"
    );
    assert!(
        !tree.contains("Show all 99 lines"),
        "missing-id tool should not offer whole-output fetch:\n{tree}"
    );
    let calls = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_whole_calls")
        .map(|(_, v)| v);
    assert_eq!(calls, Some(Value::from("")));

    app.click(r#"role:button "Ran other group missing id""#);
    app.frames(15);
    assert_eq!(app.error(), None, "opening first missing-id row in second group errored");
    assert!(app.tree().contains("other-group-secret"));
    assert!(!app.tree().contains("missing-second-output"));

    app.host
        .set_state("ui_errors_missing_mode", Value::from("second_only"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "removing first missing-id row errored");
    let tree = app.tree();
    assert!(
        !tree.contains("Ran other group missing id"),
        "removed missing-id row label persisted onto surviving row:\n{tree}"
    );
    assert!(
        tree.contains("Ran missing second"),
        "surviving missing-id row missing:\n{tree}"
    );
    assert!(
        !tree.contains("missing-second-output"),
        "surviving missing-id row inherited removed row expansion:\n{tree}"
    );

    app.host
        .set_state("ui_errors_missing_mode", Value::from("identical_both"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "switching to identical anonymous rows errored");
    app.click(r#"role:button "Ran same anon" [1]"#);
    app.frames(15);
    assert!(app.tree().contains("same-anon-out"));

    app.host
        .set_state("ui_errors_missing_mode", Value::from("identical_one"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "shrinking identical anonymous rows errored");
    assert!(
        !app.tree().contains("same-anon-out"),
        "ambiguous shrink of identical anonymous rows inherited expansion:\n{}",
        app.tree()
    );

    app.click(r#"role:button "Ran same anon""#);
    app.frames(15);
    assert!(app.tree().contains("same-anon-out"));
    app.host
        .set_state("ui_errors_missing_mode", Value::from("same_sig_diff_output"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "replacing anonymous row with same-sig different-output row errored");
    assert!(
        !app.tree().contains("replaced-invocation-out"),
        "same-signature replacement with different output inherited expansion:\n{}",
        app.tree()
    );

    app.host
        .set_state("ui_errors_missing_mode", Value::from("edit_inline_a"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "mounting anonymous inline diff row errored");
    app.click(r#"role:button "Edited inline.rs""#);
    app.frames(15);
    assert!(app.tree().contains("inline-diff-alpha"));
    app.host
        .set_state("ui_errors_missing_mode", Value::from("edit_inline_b"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "replacing anonymous inline diff row errored");
    let tree = app.tree();
    assert!(
        !tree.contains("inline-diff-alpha") && !tree.contains("inline-diff-beta"),
        "recreated anonymous inline diff row inherited previous expansion:\n{tree}"
    );

    app.click(r#"role:button "Edited inline.rs""#);
    app.frames(15);
    assert!(app.tree().contains("inline-diff-beta"));
    app.host.set_state("ui_errors_activity_mount", Value::Nil).unwrap();
    app.frames(15);
    app.host
        .set_state("ui_errors_missing_mode", Value::from("edit_inline_a"))
        .unwrap();
    app.host
        .set_state("ui_errors_activity_mount", Value::from("v2"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "remounting Activity with anonymous replacement errored");
    let tree = app.tree();
    assert!(
        !tree.contains("inline-diff-alpha") && !tree.contains("inline-diff-beta"),
        "remounted anonymous Activity row inherited previous expansion key:\n{tree}"
    );

    app.click(r#"role:button "Ran short truncated""#);
    app.frames(20);
    assert_eq!(app.error(), None, "short truncated output errored");
    assert!(app.tree().contains("full-line-5"), "expected fetched whole output");

    app.click(r#"role:button "Ran unkeyed hash id""#);
    app.frames(20);
    assert_eq!(app.error(), None, "unkeyed hash-id output errored");
    assert!(app.tree().contains("unkeyed-hash-full"));

    app.click(r#"role:button "Ran exec key truncated""#);
    app.frames(20);
    assert_eq!(app.error(), None, "9-line truncated output with execution_key errored");
    let tree = app.tree();
    assert!(tree.contains("Exit code 1"), "expected exit code pill:\n{tree}");
    assert!(
        tree.contains("exec-full-tail"),
        "expected fetched output keyed by execution_key:\n{tree}"
    );

    app.click(r#"role:button "Ran sparse blob""#);
    app.frames(20);
    assert_eq!(app.error(), None, "sparse blob lines errored");
    let tree = app.tree();
    assert!(tree.contains("sparse-first") && tree.contains("sparse-third"));

    app.click(r#"role:button "Ran collision blob""#);
    app.frames(20);
    assert_eq!(app.error(), None, "blob cache isolation check errored");
    let tree = app.tree();
    assert!(
        tree.contains("blob-cache-isolated"),
        "generic blob ref must not reuse whole-output cache:\n{tree}"
    );

    app.click(r#"role:button "Edited malformed.rs""#);
    app.frames(20);
    assert_eq!(app.error(), None, "malformed diff payload errored");
}

#[test]
fn session_tabs_mark_install_row_dropdown_and_composer_ask() {
    let mut app = mount_fixture();
    let tree = app.tree();
    assert!(tree.contains("Custom Agent"), "InstallRow without mark failed to render");
    assert!(
        tree.contains("Should users/{uid} sync on legacy devices?"),
        "ComposerAsk.Question dynamic braces failed"
    );
    assert!(tree.contains("Run command on {host}"), "ComposerAsk.Approval dynamic braces failed");
    assert_eq!(tree.matches("strip:t1").count(), 1, "TabStrip should deduplicate tab keys");
    assert_eq!(tree.matches("First row").count(), 1);
    assert_eq!(tree.matches("Duplicate row").count(), 0, "EachList should deduplicate keys");

    let first_diff_h = app.bounds(".diff-line [1]").height;
    let second_diff_h = app.bounds(".diff-line [2]").height;
    assert!(
        first_diff_h > 24.0 && second_diff_h > 24.0,
        "disambiguated duplicate Git diff row should stay wrapped (first={first_diff_h}, second={second_diff_h})"
    );
    assert!(
        tree.contains("first-occ") && tree.contains("second-occ"),
        "duplicate Git file entries should each keep their own diff lines:\n{tree}"
    );

    app.host
        .set_state("ui_errors_git_files_mode", Value::from("second_only"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "removing first duplicate Git file entry errored");
    let after_remove = app.tree();
    assert!(
        !after_remove.contains("first-occ") && after_remove.contains("second-occ"),
        "surviving duplicate Git entry retained removed entry's diff text:\n{after_remove}"
    );
    let survivor_h = app.bounds(".diff-line").height;
    assert!(survivor_h > 24.0, "surviving Git diff row should stay wrapped (h={survivor_h})");

    app.host
        .set_state("ui_errors_git_files_mode", Value::from("both"))
        .unwrap();
    app.host
        .set_state("ui_errors_git_split", Value::Bool(true))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "split mode on duplicate Git file entries with mismatched pair lengths errored");
    let split_tree = app.tree();
    assert!(
        split_tree.contains("first_hunk") && split_tree.contains("first-occ") && split_tree.contains("second-occ"),
        "split mode should render both duplicate Git entries' own pairs and hunks:\n{split_tree}"
    );

    for next in [Value::Nil, Value::from("unknown-mark"), Value::from("openai")] {
        app.host.set_state("ui_errors_mark_name", next).unwrap();
        app.frames(10);
        assert_eq!(app.error(), None, "reactive tiled Mark transition errored");
    }

    app.host.set_state("ui_errors_dropdown_open", Value::Num(1.)).unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "opening Dropdown with duplicate keys errored");
    let tree = app.tree();
    assert!(tree.contains("First Choice"), "expected deduplicated first choice:\n{tree}");
    assert!(!tree.contains("Duplicate Choice"), "duplicate choice should be filtered:\n{tree}");
    assert!(tree.contains("Branch {uid}"), "dynamic dropdown label braces failed");

    app.type_text(r#"role:textbox "Filter choices…""#, "nomatch");
    app.frames(20);
    assert_eq!(app.error(), None, "Dropdown empty callback returning nil errored");

    app.host.set_state("ui_errors_dropdown_empty", Value::Bool(true)).unwrap();
    app.frames(15);
    assert_eq!(app.error(), None, "Dropdown shrinking to empty errored");

    app.keys("Escape");
    app.frames(15);

    app.host.set_state("ui_errors_model_open", Value::Num(1.)).unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "opening ModelPicker with duplicate models/harnesses errored");
    let tree = app.tree();
    assert!(
        tree.contains("First Account Group") && !tree.contains("Second Account Group"),
        "ModelPicker controls should resolve using the first canonical duplicate model:\n{tree}"
    );
}

#[test]
fn file_viewer_ready_missing_peer_search_and_ambiguous() {
    let mut app = mount_fixture();
    let tree = app.tree();
    assert!(
        tree.contains("resource_previews.md") && tree.contains("PEER-HOST"),
        "FileViewer ready mode should render filename and foreign badge:\n{tree}"
    );
    assert!(
        tree.contains("preview-ready-body"),
        "FileViewer ready mode should render document body:\n{tree}"
    );

    app.host
        .set_state("ui_errors_fv_mode", Value::from("missing"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer missing mode errored");
    let tree = app.tree();
    assert!(
        tree.contains("resource_previews.md not found in this workspace"),
        "FileViewer missing title missing:\n{tree}"
    );
    assert!(
        tree.contains("Search on PEER-HOST"),
        "FileViewer peer search button missing:\n{tree}"
    );

    app.click(r#"role:button "Search on PEER-HOST""#);
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer peer search errored");
    let tree = app.tree();
    assert!(
        tree.contains("PEER-HOST · SharedRepo / resource_previews.md"),
        "FileViewer peer search result button missing:\n{tree}"
    );
    app.click(r#"role:button "PEER-HOST · SharedRepo / resource_previews.md""#);
    app.frames(15);
    assert_eq!(app.error(), None, "picking foreign file errored");
    let picked_foreign = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_fv_picked_foreign")
        .map(|(_, v)| v);
    assert_eq!(
        picked_foreign,
        Some(Value::from("PEER-HOST:peer-root:shared-repo:resource_previews.md"))
    );

    app.host
        .set_state("ui_errors_fv_mode", Value::from("ambiguous"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer ambiguous mode errored");
    app.click(r#"role:button "docs/resource_previews.md""#);
    app.frames(15);
    assert_eq!(app.error(), None, "picking local candidate errored");
    let picked_local = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_fv_picked_local")
        .map(|(_, v)| v);
    assert_eq!(picked_local, Some(Value::from("docs/resource_previews.md")));

    app.host
        .set_state("ui_errors_fv_mode", Value::from("ready"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer ready return errored");
    app.click(r#"role:button "Save Copy As…""#);
    app.frames(15);
    assert_eq!(app.error(), None, "FileViewer ready download errored");
    let dl_ready = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_fv_downloaded")
        .map(|(_, v)| v);
    assert_eq!(dl_ready, Some(Value::from("resource_previews.md")));

    app.host
        .set_state("ui_errors_fv_mode", Value::from("binary"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer binary mode errored");
    app.click(r#"role:button "Save Copy As…" [2]"#);
    app.frames(15);
    assert_eq!(app.error(), None, "FileViewer binary download errored");
    let dl_bin = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_fv_downloaded")
        .map(|(_, v)| v);
    assert_eq!(dl_bin, Some(Value::from("archive.tar.gz")));

    app.host
        .set_state("ui_errors_fv_mode", Value::from("large"))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "FileViewer large mode errored");
    app.click(r#"role:button "Save Copy As…" [2]"#);
    app.frames(15);
    assert_eq!(app.error(), None, "FileViewer large download errored");
    let dl_large = app
        .host
        .states()
        .into_iter()
        .find(|(k, _)| k == "ui_errors_fv_downloaded")
        .map(|(_, v)| v);
    assert_eq!(dl_large, Some(Value::from("huge.log")));
}

#[test]
fn rewind_banner_notice_modal_and_picker_mount_cleanly() {
    let mut app = mount_fixture();
    app.host
        .set_state(
            "chat_rewind_undo",
            Value::from_json(r#"{"chat":"c1","op_id":"op1","removed_count":3}"#).unwrap(),
        )
        .unwrap();
    app.host
        .set_state(
            "chat_rewind_pending_edit",
            Value::from_json(r#"{"chat":"c1","entry":"u1","head":"a2","epoch":1,"token":"tok","revert_paths":["a.rs"],"removed_count":2}"#).unwrap(),
        )
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "rewind undo banner / edit notice errored");
    let tree = app.tree();
    assert!(
        tree.contains("Rewound · 3 messages removed"),
        "rewind undo banner missing:\n{tree}"
    );
    assert!(
        tree.contains("Editing earlier prompt · reverting 1 file on send"),
        "rewind edit notice missing:\n{tree}"
    );

    app.host
        .set_state(
            "chat_rewind_modal_preview",
            Value::from_json(r#"{"chatId":"c1","targetEntryId":"u1","expectedHeadEntryId":"a2","rewindEpoch":1,"previewToken":"tok","removedCount":2,"promptText":"hi","coverage":"full","overlapWarning":false,"files":[{"path":"a.rs","action":"restore","status":"clean","defaultSelected":true}]}"#).unwrap(),
        )
        .unwrap();
    app.host
        .set_state(
            "chat_rewind_selected_paths",
            Value::from_json(r#"{"a.rs":true}"#).unwrap(),
        )
        .unwrap();
    app.host
        .set_state("chat_rewind_modal_loading", Value::Bool(false))
        .unwrap();
    app.host
        .set_state("chat_rewind_modal_open", Value::Bool(true))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "rewind modal errored");
    let tree = app.tree();
    assert!(
        tree.contains("a.rs") && tree.contains("Rewind & revert (1)"),
        "rewind modal file row or confirm button missing:\n{tree}"
    );

    app.host
        .set_state("chat_rewind_modal_open", Value::Bool(false))
        .unwrap();
    app.host
        .set_state("chat_rewind_picker_chat", Value::from("c1"))
        .unwrap();
    app.host
        .set_state("chat_rewind_picker_open", Value::Bool(true))
        .unwrap();
    app.frames(20);
    assert_eq!(app.error(), None, "rewind picker modal errored");
}
