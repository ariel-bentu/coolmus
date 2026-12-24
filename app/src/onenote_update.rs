//! Updating pages imported from OneNote with what was edited there since.
//!
//! An imported page keeps OneNote's own creation and edit times, so a newer
//! copy of the notebook can be compared with the pages here: a page is found
//! by its creation time wherever it was moved or renamed, or else (copying a
//! notebook gives its pages new creation times) by its section and title.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use coolmus_core::Page;
use coolmus_store::{sanitize_name, PageStamp, Store, StoreError};
use onenote_import::Entry;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::backend::{AppState, CmdResult};
use crate::commands::ImportProgress;

/// A page read from a OneNote file.
struct Incoming {
    file: String,
    /// Position among the file's pages.
    index: usize,
    /// The notebook, section groups and section it is in.
    folders: Vec<String>,
    page: Page,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not found in Coolmus.
    New,
    /// Edited in OneNote since it was imported.
    Changed,
    /// Edited in Coolmus since it was imported, so updating it loses that.
    /// Whether OneNote's copy changed too isn't known: only its date tells.
    EditedHere,
}

/// A page the user can choose to bring from OneNote.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    file: String,
    index: usize,
    title: String,
    folders: Vec<String>,
    status: Status,
    /// Last edit in OneNote.
    edited: u64,
    /// The page here and its last edit, unless new.
    path: Option<String>,
    edited_here: Option<u64>,
    /// For a new page: where its section's other pages are, if any are here.
    folder: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pages: Vec<Candidate>,
    /// Suggested start: the first edit made in OneNote after the import.
    since: Option<u64>,
    /// Files that couldn't be read, with the reason.
    failed: Vec<String>,
}

/// A page the user chose, as given in its [`Candidate`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    file: String,
    index: usize,
    path: Option<String>,
    folder: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Updated {
    pages: usize,
    failed: Vec<String>,
}

fn safe(name: &str, fallback: &str) -> String {
    sanitize_name(name).unwrap_or_else(|_| fallback.into())
}

fn flatten(file: &str, entry: Entry, folders: &mut Vec<String>, out: &mut Vec<Incoming>) {
    match entry {
        Entry::Section { name, pages } => {
            folders.push(safe(&name, "OneNote"));
            for mut page in pages {
                page.title = safe(&page.title, "Untitled");
                out.push(Incoming { file: file.into(), index: out.len(), folders: folders.clone(), page });
            }
        }
        Entry::Group { name, entries } => {
            folders.push(safe(&name, "OneNote"));
            for e in entries {
                flatten(file, e, folders, out);
            }
        }
    }
    folders.pop();
}

fn read(file: &str) -> Result<Vec<Incoming>, String> {
    let entry = onenote_import::read_file(Path::new(file)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    flatten(file, entry, &mut Vec::new(), &mut out);
    Ok(out)
}

/// OneNote's edit times are whole seconds; Coolmus stamps milliseconds.
fn edited_here(s: &PageStamp) -> bool {
    s.modified / 1000 * 1000 != s.modified && s.modified != s.created
}

/// (section folder, page name) of a page file.
fn place(path: &str) -> (&str, &str) {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    (dir.rsplit('/').next().unwrap_or(""), file.rsplit_once('.').map_or(file, |(stem, _)| stem))
}

/// The only item in a list, if it has just one.
fn only<T: Copy>(list: Option<&Vec<T>>) -> Option<T> {
    list.filter(|l| l.len() == 1).map(|l| l[0])
}

fn plan(mut incoming: Vec<Incoming>, here: &[PageStamp]) -> Preview {
    // The same page in two of the files: its latest edit counts.
    incoming.sort_by_key(|i| std::cmp::Reverse(i.page.modified));
    let mut seen = HashSet::new();
    incoming.retain(|i| i.page.created == 0 || seen.insert(i.page.created));

    let mut by_created: HashMap<u64, Vec<&PageStamp>> = HashMap::new();
    for s in here.iter().filter(|s| s.created != 0) {
        by_created.entry(s.created).or_default().push(s);
    }
    let mut matches: Vec<Option<&PageStamp>> = incoming
        .iter()
        .map(|i| {
            let same = by_created.get(&i.page.created)?;
            // A page duplicated here: the one still named as in OneNote.
            same.iter().find(|s| place(&s.path).1 == i.page.title).or(same.first()).copied()
        })
        .collect();

    // By name only where one page on each side has it.
    let taken: HashSet<&str> = matches.iter().flatten().map(|s| s.path.as_str()).collect();
    let mut names_here: HashMap<(&str, &str), Vec<&PageStamp>> = HashMap::new();
    for s in here.iter().filter(|s| !taken.contains(s.path.as_str())) {
        names_here.entry(place(&s.path)).or_default().push(s);
    }
    let name = |i: &Incoming| (i.folders.last().cloned().unwrap_or_default(), i.page.title.clone());
    let mut names_in: HashMap<(String, String), usize> = HashMap::new();
    for i in &incoming {
        *names_in.entry(name(i)).or_default() += 1;
    }
    for (i, m) in incoming.iter().zip(&mut matches) {
        let key = name(i);
        if m.is_none() && names_in[&key] == 1 {
            *m = only(names_here.get(&(key.0.as_str(), key.1.as_str())));
        }
    }

    // Where most of each section's pages are now.
    let mut homes: HashMap<(&str, &[String]), HashMap<&str, usize>> = HashMap::new();
    for (i, m) in incoming.iter().zip(&matches) {
        if let Some((dir, _)) = m.and_then(|s| s.path.rsplit_once('/')) {
            *homes.entry((&i.file, &i.folders)).or_default().entry(dir).or_default() += 1;
        }
    }

    let (mut first_changed, mut last_same) = (None::<u64>, None::<u64>);
    let mut pages = Vec::new();
    for (i, m) in incoming.iter().zip(&matches) {
        let edited = i.page.modified;
        let status = match m {
            None => Status::New,
            Some(s) if edited_here(s) => Status::EditedHere,
            Some(s) if edited > s.modified => {
                first_changed = Some(first_changed.map_or(edited, |f| f.min(edited)));
                Status::Changed
            }
            Some(_) => {
                last_same = last_same.max(Some(edited));
                continue;
            }
        };
        let home = homes.get(&(i.file.as_str(), i.folders.as_slice())).and_then(|h| h.iter().max_by_key(|(dir, n)| (**n, std::cmp::Reverse(**dir))));
        pages.push(Candidate {
            file: i.file.clone(),
            index: i.index,
            title: i.page.title.clone(),
            folders: i.folders.clone(),
            status,
            edited,
            path: m.map(|s| s.path.clone()),
            edited_here: m.map(|s| s.modified),
            folder: home.filter(|_| m.is_none()).map(|(dir, _)| dir.to_string()),
        });
    }
    Preview { pages, since: first_changed.or(last_same.map(|t| t + 1000)), failed: Vec::new() }
}

/// The folder for a new page: its section's, or the same path an import into
/// `folder` would give it (`folder` may be the notebook's own).
fn folder_for(store: &mut Store, folder: &str, pick: &Pick, folders: &[String]) -> Result<String, StoreError> {
    if let Some(home) = &pick.folder {
        return Ok(home.clone());
    }
    let inside = folders.first().is_some_and(|f| folder.rsplit('/').next() == Some(f));
    folders.iter().skip(usize::from(inside)).try_fold(folder.to_string(), |dir, name| store.ensure_folder(&dir, name))
}

fn bring(store: &mut Store, folder: &str, pick: &Pick, incoming: &Incoming) -> Result<(), StoreError> {
    match &pick.path {
        Some(path) => store.replace_page(path, &incoming.page),
        None => {
            let dir = folder_for(store, folder, pick, &incoming.folders)?;
            store.create_page(&dir, &incoming.page).map(|_| ())
        }
    }
}

/// Compares OneNote files with the pages in all the folders, changing nothing.
#[tauri::command]
pub async fn preview_onenote_update(state: State<'_, AppState>, files: Vec<String>) -> CmdResult<Preview> {
    let (mut incoming, mut failed) = (Vec::new(), Vec::new());
    for file in &files {
        match read(file) {
            Ok(pages) => incoming.extend(pages),
            Err(e) => failed.push(format!("{file}: {e}")),
        }
    }
    let here = state.store().page_stamps();
    Ok(Preview { failed, ..plan(incoming, &here) })
}

/// Brings the chosen pages: replaces those already here (the old file goes to
/// the Recycle Bin) and adds the new ones. One that fails doesn't stop the rest.
#[tauri::command]
pub async fn update_from_onenote(app: AppHandle, state: State<'_, AppState>, folder: String, picks: Vec<Pick>) -> CmdResult<Updated> {
    let mut by_file: HashMap<&str, Vec<&Pick>> = HashMap::new();
    for p in &picks {
        by_file.entry(&p.file).or_default().push(p);
    }
    let mut result = Updated::default();
    let (mut done, total) = (0, picks.len());
    for (file, picks) in by_file {
        let incoming = match read(file) {
            Ok(pages) => pages,
            Err(e) => {
                result.failed.push(format!("{file}: {e}"));
                continue;
            }
        };
        for pick in picks {
            let _ = app.emit("onenote-progress", ImportProgress { file: file.into(), pages_done: done, pages: total });
            done += 1;
            let Some(i) = incoming.get(pick.index) else { continue };
            match bring(&mut state.store(), &folder, pick, i) {
                Ok(()) => result.pages += 1,
                Err(e) => result.failed.push(format!("{}: {e}", i.page.title)),
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;

    fn incoming(index: usize, title: &str, created: u64, modified: u64) -> Incoming {
        let mut page = Page::new(title);
        (page.created, page.modified) = (created, modified);
        Incoming { file: "n.one".into(), index, folders: vec!["Book".into(), "Math".into()], page }
    }

    fn here(path: &str, created: u64, modified: u64) -> PageStamp {
        PageStamp { path: path.into(), created, modified }
    }

    fn found<'a>(p: &'a Preview, title: &str) -> Option<&'a Candidate> {
        p.pages.iter().find(|c| c.title == title)
    }

    #[test]
    fn only_pages_edited_since_the_import_are_offered() {
        let p = plan(
            vec![
                incoming(0, "Same", 1, 10 * DAY),
                incoming(1, "Changed", 2, 21 * DAY),
                incoming(2, "Both", 3, 22 * DAY),
                incoming(3, "New", 4, 23 * DAY),
            ],
            &[
                here("/r/Book/Math/Same.pdf", 1, 10 * DAY),
                // Renamed and moved here: still found.
                here("/r/Else/Other name.pdf", 2, 11 * DAY),
                here("/r/Book/Math/Both.pdf", 3, 20 * DAY + 123),
            ],
        );
        assert!(found(&p, "Same").is_none());
        let changed = found(&p, "Changed").unwrap();
        assert_eq!((changed.status, changed.path.as_deref()), (Status::Changed, Some("/r/Else/Other name.pdf")));
        assert_eq!(found(&p, "Both").unwrap().status, Status::EditedHere);
        let new = found(&p, "New").unwrap();
        assert_eq!((new.status, new.path.as_deref(), new.folder.as_deref()), (Status::New, None, Some("/r/Book/Math")));
        assert_eq!(p.since, Some(21 * DAY));
    }

    #[test]
    fn a_copied_notebook_is_matched_by_section_and_title() {
        let p = plan(
            vec![incoming(0, "Plan", 101, 20 * DAY), incoming(1, "Twin", 102, 20 * DAY), incoming(2, "Twin", 103, 20 * DAY)],
            &[here("/r/Book/Math/Plan.pdf", 1, 10 * DAY), here("/r/Book/Math/Twin.pdf", 2, 10 * DAY), here("/r/Book/Art/Plan.pdf", 3, 10 * DAY)],
        );
        assert_eq!(found(&p, "Plan").unwrap().path.as_deref(), Some("/r/Book/Math/Plan.pdf"));
        // Two pages with one title: never guess which to replace.
        assert!(p.pages.iter().filter(|c| c.title == "Twin").all(|c| c.status == Status::New));
    }

    #[test]
    fn a_page_in_two_files_is_offered_once_with_its_latest_edit() {
        let p = plan(vec![incoming(0, "P", 1, 20 * DAY), incoming(1, "P", 1, 30 * DAY)], &[here("/r/Book/Math/P.pdf", 1, 10 * DAY)]);
        assert_eq!(p.pages.iter().map(|c| c.edited).collect::<Vec<_>>(), [30 * DAY]);
    }

    #[test]
    fn new_sections_go_where_an_import_would_put_them() {
        let root = std::env::temp_dir().join(format!("coolmus-update-{}", coolmus_core::new_id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut store = Store::new(vec![root.clone()], Vec::new());
        let r = coolmus_store::api_path(&root);
        let pick = Pick { file: "n.one".into(), index: 0, path: None, folder: None };
        bring(&mut store, &r, &pick, &incoming(0, "A", 1, DAY)).unwrap();
        bring(&mut store, &format!("{r}/Book"), &pick, &incoming(0, "B", 2, DAY)).unwrap();
        let mut paths: Vec<String> = store.page_stamps().into_iter().map(|s| s.path).collect();
        paths.sort();
        assert_eq!(paths, [format!("{r}/Book/Math/A.pdf"), format!("{r}/Book/Math/B.pdf")]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
