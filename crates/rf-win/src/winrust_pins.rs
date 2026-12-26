//! Read and toggle pinned items in WinRust's Start menu (`%APPDATA%\topbar-start.txt`).
//! Top-level paths are unindented; groups start with `[Group Name]` at column 0 followed
//! by 2-space indented member paths (matching `plugins/topbar/src/start_pins/mod.rs`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Path to WinRust's Start menu pins file (`%APPDATA%\topbar-start.txt`).
pub fn start_pins_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("topbar-start.txt"))
}

/// Returns whether an item can be pinned to WinRust's Start menu.
pub fn is_pinnable(path: &Path, is_dir: bool) -> bool {
    if is_dir {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "exe" | "lnk" | "bat" | "cmd" | "msc" | "ps1" | "url"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum StartItem {
    App(String),
    Group { name: String, apps: Vec<String> },
}

fn flush_group(items: &mut Vec<StartItem>, pending: &mut Option<(String, Vec<String>)>) {
    if let Some((name, mut apps)) = pending.take() {
        match apps.len() {
            0 => {}
            1 => items.push(StartItem::App(apps.remove(0))),
            _ => items.push(StartItem::Group { name, apps }),
        }
    }
}

fn parse_layout(text: &str) -> Vec<StartItem> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut pending: Option<(String, Vec<String>)> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            flush_group(&mut items, &mut pending);
            if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let name = inner.trim().to_string();
                pending = Some((if name.is_empty() { "New group".into() } else { name }, Vec::new()));
            } else if seen.insert(trimmed.to_lowercase()) {
                items.push(StartItem::App(trimmed.to_string()));
            }
        } else if seen.insert(trimmed.to_lowercase()) {
            if let Some((_, apps)) = &mut pending {
                apps.push(trimmed.to_string());
            } else {
                items.push(StartItem::App(trimmed.to_string()));
            }
        }
    }
    flush_group(&mut items, &mut pending);
    items
}

fn serialize_layout(items: &[StartItem]) -> String {
    let mut lines = Vec::new();
    for item in items {
        match item {
            StartItem::App(path) => {
                let trimmed = path.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
            StartItem::Group { name, apps } => {
                let clean: Vec<&str> = apps.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                match clean.len() {
                    0 => {}
                    1 => lines.push(clean[0].to_string()),
                    _ => {
                        lines.push(format!("[{}]", name.trim()));
                        for app in clean {
                            lines.push(format!("  {app}"));
                        }
                    }
                }
            }
        }
    }
    lines.join("\n")
}

/// Checks whether `path` is already listed in `text` (case-insensitive, BOM-safe).
pub fn is_pinned_in(text: &str, path: &Path) -> bool {
    let target = path.to_string_lossy().trim().to_lowercase();
    if target.is_empty() {
        return false;
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        if !line.starts_with([' ', '\t']) && trimmed.starts_with('[') && trimmed.ends_with(']') {
            return false;
        }
        trimmed.to_lowercase() == target
    })
}

/// Toggles `path` inside `text` and returns `(updated_text, is_now_pinned)`.
pub fn toggle_in(text: &str, path: &Path) -> (String, bool) {
    let raw = path.to_string_lossy().trim().to_string();
    let target = raw.to_lowercase();
    let mut items = parse_layout(text);
    let was_pinned = items.iter().any(|item| match item {
        StartItem::App(p) => p.to_lowercase() == target,
        StartItem::Group { apps, .. } => apps.iter().any(|p| p.to_lowercase() == target),
    });

    if was_pinned {
        let mut next = Vec::with_capacity(items.len());
        for item in items {
            match item {
                StartItem::App(p) if p.to_lowercase() == target => {}
                StartItem::App(p) => next.push(StartItem::App(p)),
                StartItem::Group { name, mut apps } => {
                    apps.retain(|p| p.to_lowercase() != target);
                    match apps.len() {
                        0 => {}
                        1 => next.push(StartItem::App(apps.remove(0))),
                        _ => next.push(StartItem::Group { name, apps }),
                    }
                }
            }
        }
        (serialize_layout(&next), false)
    } else {
        if !raw.is_empty() {
            items.push(StartItem::App(raw));
        }
        (serialize_layout(&items), true)
    }
}

/// Returns whether `path` is currently pinned in `%APPDATA%\topbar-start.txt`.
pub fn is_pinned(path: &Path) -> bool {
    let Some(file) = start_pins_path() else { return false };
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    is_pinned_in(&text, path)
}

/// Pins or unpins `path` in `%APPDATA%\topbar-start.txt`. Returns `Ok(true)` if now pinned.
pub fn toggle(path: &Path) -> anyhow::Result<bool> {
    let file = start_pins_path().ok_or_else(|| anyhow::anyhow!("APPDATA is not set"))?;
    let text = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let (next, pinned) = toggle_in(&text, path);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file, next)?;
    Ok(pinned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinnable_types() {
        assert!(is_pinnable(Path::new(r"C:\Tools"), true));
        assert!(is_pinnable(Path::new(r"C:\App\foo.EXE"), false));
        assert!(is_pinnable(Path::new(r"C:\App\foo.lnk"), false));
        assert!(is_pinnable(Path::new(r"C:\App\foo.bat"), false));
        assert!(!is_pinnable(Path::new(r"C:\Docs\notes.txt"), false));
    }

    #[test]
    fn pinned_check_handles_bom_and_groups() {
        let text = "\u{feff}C:\\A.exe\n[Work]\n  C:\\B.exe\n  C:\\C.lnk\n";
        assert!(is_pinned_in(text, Path::new(r"c:\a.exe")));
        assert!(is_pinned_in(text, Path::new(r"C:\b.EXE")));
        assert!(!is_pinned_in(text, Path::new("[Work]")));
        assert!(!is_pinned_in(text, Path::new(r"C:\D.exe")));
    }

    #[test]
    fn toggle_pins_unpins_and_normalizes_groups() {
        let (text, pinned) = toggle_in("", Path::new(r"C:\A.exe"));
        assert!(pinned);
        assert_eq!(text, r"C:\A.exe");

        let (text, pinned) = toggle_in(&text, Path::new(r"c:\a.exe"));
        assert!(!pinned);
        assert_eq!(text, "");

        let grouped = "[Tools]\n  C:\\One.exe\n  C:\\Two.exe\nC:\\Three.exe";
        let (text, pinned) = toggle_in(grouped, Path::new(r"C:\One.exe"));
        assert!(!pinned);
        assert_eq!(text, "C:\\Two.exe\nC:\\Three.exe");
    }
}
