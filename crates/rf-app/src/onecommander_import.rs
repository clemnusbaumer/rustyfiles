//! Imports folder favorites from OneCommander's Favorites.json into the sidebar.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::settings::{Settings, SidebarFolder, SidebarGroup};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Favorite {
    full_path: String,
    project: Option<String>,
    alias: Option<String>,
    #[serde(default)]
    sort_order: i64,
    is_folder: bool,
}

#[derive(Default)]
pub struct Favorites {
    pub pinned: Vec<SidebarFolder>,
    pub groups: Vec<SidebarGroup>,
    pub skipped: usize,
}

pub fn parse(text: &str) -> serde_json::Result<Favorites> {
    let rows: Vec<Favorite> = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    let mut favorites = Favorites::default();
    let mut pinned = Vec::new();
    let mut groups = Vec::<(String, Vec<(i64, SidebarFolder)>)>::new();

    for row in rows {
        let Some(path) = row.is_folder.then(|| favorite_path(&row.full_path)).flatten() else {
            favorites.skipped += 1;
            continue;
        };
        let label = row.alias.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
        let entry = (row.sort_order, SidebarFolder { path, label });
        let project = row.project.as_deref().unwrap_or_default().trim();
        if project.is_empty() {
            pinned.push(entry);
        } else if let Some((_, folders)) = groups.iter_mut().find(|(name, _)| name.to_lowercase() == project.to_lowercase()) {
            folders.push(entry);
        } else {
            groups.push((project.to_owned(), vec![entry]));
        }
    }

    favorites.pinned = ordered(pinned);
    favorites.groups = groups.into_iter().map(|(name, rows)| SidebarGroup { name, folders: ordered(rows), folded: false }).collect();
    Ok(favorites)
}

fn favorite_path(path: &str) -> Option<PathBuf> {
    let path = path.trim();
    if path.contains('\0') {
        return None;
    }
    match path {
        "\\" => return Some("shell:MyComputerFolder".into()),
        p if p.eq_ignore_ascii_case("%RecycleBin%") => return Some("shell:RecycleBinFolder".into()),
        _ => {}
    }

    // Keep offline and removable paths as saved. A bare drive letter identifies its root.
    match path.as_bytes() {
        [drive, b':'] if drive.is_ascii_alphabetic() => Some(format!("{path}\\").into()),
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic() => Some(path.into()),
        _ if path.strip_prefix(r"\\").is_some_and(|tail| tail.split('\\').filter(|part| !part.is_empty()).count() >= 2) => Some(path.into()),
        _ => None,
    }
}

fn ordered(mut rows: Vec<(i64, SidebarFolder)>) -> Vec<SidebarFolder> {
    // Stable sort keeps export order when OneCommander assigns the same SortOrder to several rows.
    rows.sort_by_key(|(order, _)| *order);
    let mut sorted = Vec::new();
    merge_rows(&mut sorted, rows.into_iter().map(|(_, row)| row));
    sorted
}

fn same_target(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn merge_rows(rows: &mut Vec<SidebarFolder>, incoming: impl IntoIterator<Item = SidebarFolder>) {
    for entry in incoming {
        if let Some(row) = rows.iter_mut().find(|row| same_target(&row.path, &entry.path)) {
            if entry.label.is_some() {
                row.label = entry.label;
            }
        } else {
            rows.push(entry);
        }
    }
}

pub fn merge(settings: &mut Settings, favorites: Favorites, default_pins: Vec<SidebarFolder>) {
    if !favorites.pinned.is_empty() {
        merge_rows(settings.pinned.get_or_insert(default_pins), favorites.pinned);
        settings.sidebar_hidden.retain(|section| section != "pinned");
        settings.sidebar_folded.retain(|section| section != "pinned");
    }
    if !favorites.groups.is_empty() {
        settings.sidebar_groups_on = true;
        for group in favorites.groups {
            if let Some(existing) = settings.sidebar_groups.iter_mut().find(|g| g.name.to_lowercase() == group.name.to_lowercase()) {
                merge_rows(&mut existing.folders, group.folders);
            } else {
                settings.sidebar_groups.push(group);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_grouped_and_ungrouped_favorites_without_duplicating_them() {
        let text = r#"[
            {"FullPath":"C:\\Later", "Project":"Work", "SortOrder":5, "Alias":" Later ", "IsFolder":true},
            {"FullPath":"\\", "Project":"Work", "SortOrder":0, "IsFolder":true},
            {"FullPath":"%RecycleBin%", "Project":"Work", "SortOrder":0, "Alias":"Bin", "IsFolder":true},
            {"FullPath":"c:\\LATER", "Project":"work", "SortOrder":5, "Alias":"", "IsFolder":true},
            {"FullPath":"D:", "Project":"", "Alias":"Offline", "IsFolder":true},
            {"FullPath":"C:\\Note.txt", "Project":"Work", "IsFolder":false}
        ]"#;
        let mut settings = Settings::default();
        for _ in 0..2 {
            let imported = parse(text).unwrap();
            assert_eq!(imported.skipped, 1);
            merge(&mut settings, imported, vec![PathBuf::from(r"C:\Original").into()]);
        }
        assert!(settings.sidebar_groups_on);
        assert_eq!(settings.sidebar_groups.len(), 1);
        let rows = &settings.sidebar_groups[0].folders;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].path, PathBuf::from("shell:MyComputerFolder"));
        assert_eq!(rows[1].path, PathBuf::from("shell:RecycleBinFolder"));
        assert_eq!(rows[2].label.as_deref(), Some("Later"));
        let pins = settings.pinned.unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].path, PathBuf::from(r"C:\Original"));
        assert_eq!(pins[1].path, PathBuf::from("D:\\"));
        assert_eq!(pins[1].label.as_deref(), Some("Offline"));
        assert!(parse("{}").is_err());
    }
}
