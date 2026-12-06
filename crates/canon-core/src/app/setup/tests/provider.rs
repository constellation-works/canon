//! How setup reads a provider's own plugin manager: the keys of Claude
//! Code's installed plugins and the plugin tables of Codex's configuration,
//! never a mention elsewhere.

use crate::app::setup::provider::{claude_holds, codex_holds};

#[test]
fn claude_holds_canon_only_as_a_plugin_key() {
    assert!(claude_holds(br#"{"plugins": {"canon@canon-local": []}}"#));
    assert!(!claude_holds(br#"{"plugins": {"canonical@x": []}}"#));
    assert!(!claude_holds(br#"{"plugins": {}, "note": "\"canon@x\""}"#));
    assert!(!claude_holds(b"not json"));
}

#[test]
fn codex_holds_canon_only_as_a_plugin_table() {
    assert!(codex_holds(
        "[plugins.\"canon@canon-local\"]\nenabled = true\n"
    ));
    assert!(codex_holds("  [plugins.\"canon@x\"] # here\n"));
    assert!(!codex_holds("# [plugins.\"canon@x\"]\n"));
    assert!(!codex_holds("note = '[plugins.\"canon@x\"]'\n"));
    assert!(!codex_holds("[plugins.\"canonical@x\"]\n"));
    assert!(codex_holds("[plugins.\"canon@x\".mcp]\nenabled = true\n"));
    assert!(codex_holds("[plugins]\n\"canon@x\" = { enabled = true }\n"));
    assert!(!codex_holds("[other]\n\"canon@x\" = { enabled = true }\n"));
    assert!(!codex_holds("[plugins]\nx = 1\n[mcp]\n\"canon@x\" = 1\n"));
}
