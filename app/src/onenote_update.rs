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
    /// The folders below the picked one, then the notebook, section groups and
    /// section it is in.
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
    /// For a new page: its section's folder here, or for a new section the one
    /// to create beside the notebook's others. None if none of them are here.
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

/// The folders between `root` and what `file` holds: the notebook's folder
/// (which names the notebook itself) or the section file.
fn folders_above(root: &Path, file: &Path) -> Vec<String> {
    let notebook = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("onetoc2"));
    let item = if notebook { file.parent().unwrap_or(file) } else { file };
    let above = item.parent().and_then(|p| p.strip_prefix(root).ok());
    above.into_iter().flat_map(|p| p.components()).map(|c| safe(&c.as_os_str().to_string_lossy(), "OneNote")).collect()
}

/// Reads a file found in the picked folder `root`.
fn read(root: &str, file: &str) -> Result<Vec<Incoming>, String> {
    let entry = onenote_import::read_file(Path::new(file)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    flatten(file, entry, &mut folders_above(Path::new(root), Path::new(file)), &mut out);
    Ok(out)
}

/// OneNote's edit times are whole seconds; Coolmus stamps milliseconds.
fn edited_here(s: &PageStamp) -> bool {
    s.modified / 1000 * 1000 != s.modified && s.modified != s.created
}

/// A page file's name without its extension.
fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// A page's name with the last `depth` folders it is in.
fn place<'a>(folders: impl DoubleEndedIterator<Item = &'a str>, name: &'a str, depth: usize) -> Vec<&'a str> {
    std::iter::once(name).chain(folders.rev().take(depth)).collect()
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
            same.iter().find(|s| stem(&s.path) == i.page.title).or(same.first()).copied()
        })
        .collect();

    // By name only where one page on each side has it: first with the notebook's
    // (or section group's) name, then in case that was renamed, without.
    for depth in [2, 1] {
        let taken: HashSet<&str> = matches.iter().flatten().map(|s| s.path.as_str()).collect();
        let mut names_here: HashMap<Vec<String>, Vec<&PageStamp>> = HashMap::new();
        for s in here.iter().filter(|s| !taken.contains(s.path.as_str())) {
            let dir = s.path.rsplit_once('/').map_or("", |(dir, _)| dir);
            names_here.entry(place(dir.split('/'), stem(&s.path), depth).into_iter().map(String::from).collect()).or_default().push(s);
        }
        let name = |i: &'_ Incoming| -> Vec<String> { place(i.folders.iter().map(String::as_str), &i.page.title, depth).into_iter().map(String::from).collect() };
        let mut names_in: HashMap<Vec<String>, usize> = HashMap::new();
        for (i, _) in incoming.iter().zip(&matches).filter(|(_, m)| m.is_none()) {
            *names_in.entry(name(i)).or_default() += 1;
        }
        for (i, m) in incoming.iter().zip(&mut matches).filter(|(_, m)| m.is_none()) {
            let key = name(i);
            if names_in[&key] == 1 {
                *m = only(names_here.get(&key));
            }
        }
    }

    // Where most of each section's pages are now, and the folder most of a
    // notebook's (or section group's) sections are in: a new one goes beside them.
    let mut homes: HashMap<(&str, &[String]), HashMap<&str, usize>> = HashMap::new();
    for (i, m) in incoming.iter().zip(&matches) {
        if let Some((dir, _)) = m.and_then(|s| s.path.rsplit_once('/')) {
            *homes.entry((&i.file, &i.folders)).or_default().entry(dir).or_default() += 1;
            if let (Some((_, [_, ..])), Some((parent, _))) = (i.folders.split_last(), dir.rsplit_once('/')) {
                *homes.entry((&i.file, &i.folders[..i.folders.len() - 1])).or_default().entry(parent).or_default() += 1;
            }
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
        let home = |folders: &[String]| {
            let votes = homes.get(&(i.file.as_str(), folders))?;
            votes.iter().max_by_key(|(dir, n)| (**n, std::cmp::Reverse(**dir))).map(|(dir, _)| dir.to_string())
        };
        let beside = || i.folders.split_last().and_then(|(section, above)| Some(format!("{}/{section}", home(above)?)));
        pages.push(Candidate {
            file: i.file.clone(),
            index: i.index,
            title: i.page.title.clone(),
            folders: i.folders.clone(),
            status,
            edited,
            path: m.map(|s| s.path.clone()),
            edited_here: m.map(|s| s.modified),
            folder: if m.is_none() { home(&i.folders).or_else(beside) } else { None },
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

/// A picked folder and the OneNote files in it.
#[derive(Serialize)]
pub struct Found {
    root: String,
    files: Vec<String>,
}

/// Lets the user pick a folder and finds the notebooks and sections in it, at
/// any depth. None if cancelled.
#[tauri::command]
pub async fn pick_onenote_folder() -> CmdResult<Option<Found>> {
    let Some(dir) = rfd::AsyncFileDialog::new().pick_folder().await else { return Ok(None) };
    let files = onenote_import::find_files(dir.path()).map_err(|e| e.to_string())?;
    Ok(Some(Found { root: dir.path().display().to_string(), files: files.iter().map(|f| f.display().to_string()).collect() }))
}

/// Compares OneNote files with the pages in all the folders, changing nothing.
#[tauri::command]
pub async fn preview_onenote_update(state: State<'_, AppState>, root: String, files: Vec<String>) -> CmdResult<Preview> {
    let (mut incoming, mut failed) = (Vec::new(), Vec::new());
    for file in &files {
        match read(&root, file) {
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
pub async fn update_from_onenote(app: AppHandle, state: State<'_, AppState>, root: String, folder: String, picks: Vec<Pick>) -> CmdResult<Updated> {
    let mut by_file: HashMap<&str, Vec<&Pick>> = HashMap::new();
    for p in &picks {
        by_file.entry(&p.file).or_default().push(p);
    }
    let mut result = Updated::default();
    let (mut done, total) = (0, picks.len());
    for (file, picks) in by_file {
        let incoming = match read(&root, file) {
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
    fn same_section_and_title_in_two_notebooks_are_told_apart() {
        let mut other = incoming(0, "Plan", 102, 20 * DAY);
        (other.file, other.folders[0]) = ("m.one".into(), "Book 2".into());
        let p = plan(vec![incoming(0, "Plan", 101, 20 * DAY), other], &[here("/r/Book/Math/Plan.pdf", 1, DAY), here("/r/Book 2/Math/Plan.pdf", 2, DAY)]);
        let mut paths: Vec<_> = p.pages.iter().map(|c| (c.folders[0].as_str(), c.path.as_deref().unwrap())).collect();
        paths.sort();
        assert_eq!(paths, [("Book", "/r/Book/Math/Plan.pdf"), ("Book 2", "/r/Book 2/Math/Plan.pdf")]);
    }

    #[test]
    fn folders_below_the_picked_one_are_kept() {
        let above = |file: &str| folders_above(Path::new("/dl/top"), Path::new(file));
        assert_eq!(above("/dl/top/folder1/Open Notebook.onetoc2"), [""; 0]); // folder1 is the notebook
        assert_eq!(above("/dl/top/folder1/Book/Open Notebook.onetoc2"), ["folder1"]);
        assert_eq!(above("/dl/top/folder2/Math.one"), ["folder2"]);
        assert_eq!(above("/dl/top/Open Notebook.onetoc2"), [""; 0]); // the picked folder is the notebook
    }

    #[test]
    fn a_new_section_goes_beside_the_notebooks_other_sections() {
        // The sections are directly in /r here, without a folder for the notebook.
        let at = |section: &str, title: &str, created| {
            let mut i = incoming(created as usize, title, created, 20 * DAY);
            i.folders = vec!["Download".into(), section.into()];
            i
        };
        let p = plan(vec![at("folder1", "Old", 1), at("folder1", "New", 2), at("folder3", "First", 3)], &[here("/r/folder1/Old.pdf", 1, 10 * DAY)]);
        assert_eq!(found(&p, "New").unwrap().folder.as_deref(), Some("/r/folder1"));
        assert_eq!(found(&p, "First").unwrap().folder.as_deref(), Some("/r/folder3"));

        let root = std::env::temp_dir().join(format!("coolmus-beside-{}", coolmus_core::new_id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut store = Store::new(vec![root.clone()], Vec::new());
        let r = coolmus_store::api_path(&root);
        let pick = Pick { file: "n.one".into(), index: 0, path: None, folder: Some(format!("{r}/folder3")) };
        bring(&mut store, &r, &pick, &at("folder3", "First", 3)).unwrap();
        // Separate section files, without a notebook file.
        let mut loose = at("folder2", "Loose", 4);
        loose.folders.remove(0);
        bring(&mut store, &r, &Pick { folder: None, ..pick }, &loose).unwrap();
        let paths: Vec<String> = store.page_stamps().into_iter().map(|s| s.path).collect();
        assert_eq!(paths, [format!("{r}/folder2/Loose.pdf"), format!("{r}/folder3/First.pdf")]);
        std::fs::remove_dir_all(root).unwrap();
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
