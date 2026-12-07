//! `CHANGELOG.md` has a section for the version in `Cargo.toml` (#75), so a
//! release PR that bumps the version without writing it fails CI before
//! the tag. The heading is matched the way the Release workflow's `awk`
//! finds it: a line starting `## vX.Y.Z `, up to the next `## `.

fn section<'a>(changelog: &'a str, version: &str) -> Option<Vec<&'a str>> {
    let heading = format!("## v{version} ");
    let mut lines = changelog.lines().skip_while(|l| !l.starts_with(&heading));
    lines.next()?;
    Some(lines.take_while(|l| !l.starts_with("## ")).filter(|l| !l.trim().is_empty()).collect())
}

#[test]
fn the_changelog_has_a_section_for_this_version() {
    let changelog = include_str!("../CHANGELOG.md");
    let version = env!("CARGO_PKG_VERSION");
    let body = section(changelog, version)
        .unwrap_or_else(|| panic!("CHANGELOG.md has no `## v{version} — <date>` section; write it in the release PR"));
    assert!(!body.is_empty(), "CHANGELOG.md's v{version} section is empty");
}

#[test]
fn a_section_ends_at_the_next_heading() {
    let text = "# Changelog\n\n## v1.1.0 — 2026-01-02\n\n- one\n\n## v1.0.0 — 2026-01-01\n\n- zero\n";
    assert_eq!(section(text, "1.1.0"), Some(vec!["- one"]));
    assert_eq!(section(text, "1.0.0"), Some(vec!["- zero"]));
    assert_eq!(section(text, "1.0"), None, "a prefix of a version is not its section");
}
