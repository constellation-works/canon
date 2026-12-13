//! The files `canon setup` installs, embedded in the binary from the
//! repository's `plugin/` tree, which `make plugin-check` keeps equal to the
//! skill's source, so the binary carries the plugin as it ships.

/// A file of `plugin/<dir>`, named relative to that directory, with its bytes.
macro_rules! plugin {
    ($dir:literal, $path:literal) => {
        (
            $path,
            include_bytes!(concat!("../../../../../plugin/", $dir, $path)) as &[u8],
        )
    };
}

/// The skill's files, relative to its directory, `SKILL.md` last so the
/// entry point appears after every file it links to.
pub(super) const SKILL: [(&str, &[u8]); 8] = [
    plugin!("skills/canon/", "evals/cases.md"),
    plugin!("skills/canon/", "references/adopt.md"),
    plugin!("skills/canon/", "references/amend.md"),
    plugin!("skills/canon/", "references/discovery.md"),
    plugin!("skills/canon/", "references/foresight.md"),
    plugin!("skills/canon/", "references/inbox-triage.md"),
    plugin!("skills/canon/", "references/upkeep.md"),
    plugin!("skills/canon/", "SKILL.md"),
];

/// Antigravity's plugin manifest and MCP entry, written beside the skill.
pub(super) const ANTIGRAVITY: [(&str, &[u8]); 2] =
    [plugin!("", "plugin.json"), plugin!("", "mcp.json")];
