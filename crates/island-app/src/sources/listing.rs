//! Lists dropped folders on a worker so the island stays responsive.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::Builder;
use std::time::SystemTime;

use island_core::files::DroppedFile;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const MSG_LISTED: u32 = WM_APP + 32;
pub const MOST_FILES: usize = 20_000;
pub(super) const MOST_NAME_BYTES: usize = 60_000;

#[derive(Debug)]
pub struct Listed {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub is_folder: bool,
}

#[derive(Debug)]
pub enum Item {
    File {
        path: PathBuf,
        name: String,
        size: u64,
    },
    Folder {
        name: String,
        entries: Vec<Listed>,
        skipped: usize,
    },
}

impl Item {
    pub fn size(&self) -> u64 {
        match self {
            Self::File { size, .. } => *size,
            Self::Folder { entries, .. } => entries
                .iter()
                .filter(|entry| !entry.is_folder)
                .map(|entry| entry.size)
                .fold(0, u64::saturating_add),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::File { name, .. } | Self::Folder { name, .. } => name,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListError {
    TooMany,
    Stopped,
}

pub fn list(paths: &[DroppedFile], stop: &AtomicBool) -> Result<Vec<Item>, ListError> {
    check_stop(stop)?;
    // Reserve file names even when those files come after a folder in the drop.
    let mut names = HashSet::new();
    for file in paths {
        check_stop(stop)?;
        if !file.is_folder {
            names.insert(file.name().to_lowercase());
        }
    }

    let mut items = Vec::with_capacity(paths.len());
    let mut next_suffix = HashMap::new();
    let mut seen = 0;
    for file in paths {
        check_stop(stop)?;
        let path: PathBuf = Path::new(&file.path).components().collect();
        let name = file.name();
        if file.is_folder {
            let base = name.trim_end_matches(':');
            let base = if base.is_empty() { "Folder" } else { base };
            let mut candidate = base.to_owned();
            while !names.insert(candidate.to_lowercase()) {
                check_stop(stop)?;
                let suffix = next_suffix.entry(base.to_lowercase()).or_insert(2_usize);
                candidate = format!("{base} ({suffix})");
                *suffix += 1;
            }
            items.push(list_folder(path, candidate, &mut seen, stop)?);
        } else {
            items.push(Item::File {
                path,
                name: name.to_owned(),
                size: file.size,
            });
        }
    }
    Ok(items)
}

fn check_stop(stop: &AtomicBool) -> Result<(), ListError> {
    if stop.load(Ordering::Relaxed) {
        return Err(ListError::Stopped);
    }
    Ok(())
}

fn list_folder(
    path: PathBuf,
    name: String,
    seen: &mut usize,
    stop: &AtomicBool,
) -> Result<Item, ListError> {
    let mut entries = Vec::new();
    let mut skipped = 0;
    let mut pending = vec![(path, name.clone())];
    while let Some((path, relative)) = pending.pop() {
        check_stop(stop)?;
        if relative.len() > MOST_NAME_BYTES {
            skipped += 1;
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            skipped += 1;
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            skipped += 1;
            continue;
        }
        let Ok(children) = fs::read_dir(&path) else {
            skipped += 1;
            continue;
        };
        for child in children {
            check_stop(stop)?;
            *seen += 1;
            if *seen > MOST_FILES {
                return Err(ListError::TooMany);
            }
            let Ok(child) = child else {
                skipped += 1;
                continue;
            };
            let child_name = format!("{relative}/{}", child.file_name().to_string_lossy());
            if child_name.len() > MOST_NAME_BYTES {
                skipped += 1;
                continue;
            }
            let Ok(info) = child.metadata() else {
                skipped += 1;
                continue;
            };
            if info.file_type().is_symlink() {
                skipped += 1;
            } else if info.is_dir() {
                pending.push((child.path(), child_name));
            } else if info.is_file() {
                entries.push(Listed {
                    path: child.path(),
                    name: child_name,
                    size: info.len(),
                    modified: info.modified().ok(),
                    is_folder: false,
                });
            } else {
                skipped += 1;
            }
        }
        entries.push(Listed {
            path,
            name: relative,
            size: 0,
            modified: metadata.modified().ok(),
            is_folder: true,
        });
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    check_stop(stop)?;
    Ok(Item::Folder {
        name,
        entries,
        skipped,
    })
}

pub struct Listing {
    stop: Arc<AtomicBool>,
    result: Receiver<Result<Vec<Item>, ListError>>,
}

impl Listing {
    pub fn start(window: HWND, files: Vec<DroppedFile>) -> Self {
        let window = window.0 as isize;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let (sender, result) = channel();
        let worker_sender = sender.clone();
        if Builder::new()
            .name("share-list".into())
            .spawn(move || {
                if worker_sender.send(list(&files, &worker_stop)).is_ok() {
                    post_listed(window);
                }
            })
            .is_err()
        {
            let _ = sender.send(Err(ListError::Stopped));
            post_listed(window);
        }
        Self { stop, result }
    }

    pub fn result(&self) -> Option<Result<Vec<Item>, ListError>> {
        self.result.try_recv().ok()
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn post_listed(window: isize) {
    if window != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), MSG_LISTED, WPARAM(0), LPARAM(0)) };
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    pub(in crate::sources) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(in crate::sources) fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path =
                    std::env::temp_dir().join(format!("islora-share-{}-{id}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("{error}"),
                }
            }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("remove test directory");
        }
    }

    fn dropped(path: &Path, is_folder: bool) -> DroppedFile {
        DroppedFile {
            path: path.to_str().unwrap().into(),
            size: 0,
            is_folder,
        }
    }

    #[test]
    fn nested_and_empty_folders_are_sorted_and_renamed_together() {
        let dir = TempDir::new();
        let first = dir.0.join("one").join("Docs");
        let second = dir.0.join("two").join("docs");
        let file = dir.0.join("three").join("DOCS");
        fs::create_dir_all(first.join("empty")).unwrap();
        fs::create_dir_all(first.join("nested")).unwrap();
        fs::write(first.join("nested").join("a.txt"), b"abc").unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, []).unwrap();
        let items = list(
            &[
                dropped(&first, true),
                dropped(&second, true),
                dropped(&file, false),
            ],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            items.iter().map(Item::name).collect::<Vec<_>>(),
            ["Docs (2)", "docs (3)", "DOCS"]
        );
        assert_eq!(items[0].size(), 3);
        assert!(items[0].is_folder());
        let Item::Folder {
            entries,
            skipped: 0,
            ..
        } = &items[0]
        else {
            panic!("expected folder")
        };
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.name.as_str(), entry.size, entry.is_folder))
                .collect::<Vec<_>>(),
            [
                ("Docs (2)", 0, true),
                ("Docs (2)/empty", 0, true),
                ("Docs (2)/nested", 0, true),
                ("Docs (2)/nested/a.txt", 3, false)
            ]
        );
        assert!(entries[3].modified.is_some());
        let Item::Folder {
            entries,
            skipped: 0,
            ..
        } = &items[1]
        else {
            panic!("expected folder")
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "docs (3)");
    }

    #[test]
    fn the_limit_counts_files_and_folders_across_drops() {
        let dir = TempDir::new();
        let first = dir.0.join("a");
        let second = dir.0.join("b");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        for index in 0..MOST_FILES {
            fs::write(first.join(index.to_string()), []).unwrap();
        }
        let paths = [dropped(&first, true), dropped(&second, true)];
        let stop = AtomicBool::new(false);
        assert!(list(&paths, &stop).is_ok());
        fs::create_dir(second.join("empty")).unwrap();
        assert_eq!(list(&paths, &stop).unwrap_err(), ListError::TooMany);
    }

    #[test]
    fn stop_cancels_listing() {
        let dir = TempDir::new();
        assert_eq!(
            list(&[dropped(&dir.0, true)], &AtomicBool::new(true)).unwrap_err(),
            ListError::Stopped,
        );
    }

    #[test]
    fn the_worker_delivers_the_result_without_joining() {
        let dir = TempDir::new();
        let listing = Listing::start(HWND::default(), vec![dropped(&dir.0, true)]);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let items = loop {
            if let Some(result) = listing.result() {
                break result.unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "listing timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(
            matches!(&items[..], [Item::Folder { entries, skipped: 0, .. }] if entries.len() == 1)
        );
    }

    #[test]
    fn links_are_skipped_inside_a_folder_and_as_a_drop() {
        let dir = TempDir::new();
        let root = dir.0.join("root");
        let target = dir.0.join("target");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("secret"), b"abc").unwrap();
        let link = root.join("link");
        match std::os::windows::fs::symlink_dir(&target, &link) {
            Ok(()) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(1314) =>
            {
                return;
            }
            Err(error) => panic!("{error}"),
        }
        let items = list(
            &[dropped(&root, true), dropped(&link, true)],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(
            matches!(&items[0], Item::Folder { entries, skipped: 1, .. } if entries.len() == 1)
        );
        assert!(
            matches!(&items[1], Item::Folder { entries, skipped: 1, .. } if entries.is_empty())
        );
    }
}
