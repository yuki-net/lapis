//! Host の FileTree 応答を Desktop と同じ順序で平坦化する純粋ロジック。
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::future::Future;
use std::path::{Path, PathBuf};

use client_api::{FileTreeEntry, FileTreeKind, WorkspaceRelativePath};
use workspace::{FileEntry, FileEntryKind};

use crate::web_replica::ROOT;

/// ファイルツリー取得の上限。超過した分は捨て、`TreeFetch::truncated` で知らせる。
pub(crate) const MAX_TREE_ENTRIES: usize = 5000;

/// directory 直下の一覧を取得する境界。実接続は Web transport、test は fake tree が実装する。
pub(crate) trait TreeLister {
    fn list(
        &self,
        directory: Option<WorkspaceRelativePath>,
    ) -> impl Future<Output = Result<Vec<FileTreeEntry>, String>>;
}

/// 平坦化の結果。`truncated` は上限による打ち切りの有無。
pub(crate) struct TreeFetch {
    pub(crate) entries: Vec<FileEntry>,
    pub(crate) truncated: bool,
}

impl TreeFetch {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            truncated: false,
        }
    }
}

/// Host のファイルツリーを depth-first pre-order で平坦化する。
///
/// 各階層の並びは Host が返した順序（directory first、その中で名前順）をそのまま使い、
/// Web 側では並べ替えない。Symlink は Desktop と同じく File として扱い、中は取得しない。
pub(crate) async fn collect_tree<L: TreeLister>(
    lister: &L,
    directory: Option<WorkspaceRelativePath>,
    tree: &mut TreeFetch,
) -> Result<(), String> {
    for entry in lister.list(directory).await? {
        if tree.entries.len() >= MAX_TREE_ENTRIES {
            tree.truncated = true;
            return Ok(());
        }
        let relative = PathBuf::from(entry.path.as_str());
        let is_directory = entry.kind == FileTreeKind::Directory;
        tree.entries.push(FileEntry {
            path: Path::new(ROOT).join(&relative),
            depth: relative.components().count().saturating_sub(1),
            relative_path: relative,
            kind: if is_directory {
                FileEntryKind::Directory
            } else {
                FileEntryKind::File
            },
        });
        if is_directory {
            Box::pin(collect_tree(lister, Some(entry.path), tree)).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use client_api::{FileTreeEntry, FileTreeKind, WorkspaceRelativePath};
    use workspace::FileEntryKind;

    use super::{MAX_TREE_ENTRIES, TreeFetch, TreeLister, collect_tree};
    use crate::web_replica::ROOT;

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut context = Context::from_waker(Waker::noop());
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => panic!("fake tree は pending を返さない"),
            }
        }
    }

    fn entry(path: &str, kind: FileTreeKind) -> FileTreeEntry {
        FileTreeEntry {
            name: path.rsplit('/').next().unwrap().to_owned(),
            path: WorkspaceRelativePath::parse(path).unwrap(),
            kind,
        }
    }

    /// directory の path -> その直下の一覧（Host が返す順序のまま）を持つ fake。
    struct FakeTree {
        directories: HashMap<String, Vec<FileTreeEntry>>,
        requested: RefCell<Vec<String>>,
    }

    impl FakeTree {
        fn new(directories: &[(&str, Vec<FileTreeEntry>)]) -> Self {
            Self {
                directories: directories
                    .iter()
                    .map(|(key, entries)| (key.to_string(), entries.clone()))
                    .collect(),
                requested: RefCell::new(Vec::new()),
            }
        }
    }

    impl TreeLister for FakeTree {
        async fn list(
            &self,
            directory: Option<WorkspaceRelativePath>,
        ) -> Result<Vec<FileTreeEntry>, String> {
            let key = directory
                .as_ref()
                .map_or_else(String::new, |path| path.as_str().to_owned());
            self.requested.borrow_mut().push(key.clone());
            Ok(self.directories.get(&key).cloned().unwrap_or_default())
        }
    }

    fn relative_paths(fetch: &TreeFetch) -> Vec<String> {
        fetch
            .entries
            .iter()
            .map(|entry| entry.relative_path.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn flattens_in_depth_first_pre_order_preserving_host_order() {
        let tree = FakeTree::new(&[
            (
                "",
                vec![
                    entry("A", FileTreeKind::Directory),
                    entry("b", FileTreeKind::File),
                    entry("C", FileTreeKind::Directory),
                ],
            ),
            (
                "A",
                vec![
                    entry("A/A1", FileTreeKind::Directory),
                    entry("A/a2", FileTreeKind::File),
                ],
            ),
            ("A/A1", vec![entry("A/A1/a3", FileTreeKind::File)]),
            ("C", vec![entry("C/c1", FileTreeKind::File)]),
        ]);
        let mut fetch = TreeFetch::new();
        block_on(collect_tree(&tree, None, &mut fetch)).unwrap();
        assert_eq!(
            relative_paths(&fetch),
            ["A", "A/A1", "A/A1/a3", "A/a2", "b", "C", "C/c1"]
        );
        let kinds: Vec<FileEntryKind> = fetch.entries.iter().map(|entry| entry.kind).collect();
        assert_eq!(
            kinds,
            [
                FileEntryKind::Directory,
                FileEntryKind::Directory,
                FileEntryKind::File,
                FileEntryKind::File,
                FileEntryKind::File,
                FileEntryKind::Directory,
                FileEntryKind::File,
            ]
        );
        let depths: Vec<usize> = fetch.entries.iter().map(|entry| entry.depth).collect();
        assert_eq!(depths, [0, 1, 2, 1, 0, 0, 1]);
        // Web の仮想 root の付与は従来通り。
        assert!(
            fetch
                .entries
                .iter()
                .all(|entry| entry.path.starts_with(ROOT))
        );
        assert!(!fetch.truncated);
        // 取得は directory だけ。順序も pre-order に一致する。
        assert_eq!(tree.requested.borrow().as_slice(), ["", "A", "A/A1", "C"]);
    }

    #[test]
    fn symlink_is_listed_as_file_and_not_entered() {
        let tree = FakeTree::new(&[
            (
                "",
                vec![
                    entry("link", FileTreeKind::Symlink),
                    entry("dir", FileTreeKind::Directory),
                ],
            ),
            ("dir", vec![entry("dir/inner", FileTreeKind::File)]),
            // symlink 先の一覧があっても取得しない。
            ("link", vec![entry("link/target", FileTreeKind::File)]),
        ]);
        let mut fetch = TreeFetch::new();
        block_on(collect_tree(&tree, None, &mut fetch)).unwrap();
        assert_eq!(relative_paths(&fetch), ["link", "dir", "dir/inner"]);
        let kinds: Vec<FileEntryKind> = fetch.entries.iter().map(|entry| entry.kind).collect();
        assert_eq!(
            kinds,
            [
                FileEntryKind::File,
                FileEntryKind::Directory,
                FileEntryKind::File,
            ]
        );
        assert_eq!(tree.requested.borrow().as_slice(), ["", "dir"]);
    }

    #[test]
    fn truncation_is_flagged_at_the_max_tree_entries_boundary() {
        let files = |count: usize| {
            (0..count)
                .map(|index| entry(&format!("f{index}"), FileTreeKind::File))
                .collect::<Vec<_>>()
        };
        // 上限ちょうどは打ち切りにならない。
        let tree = FakeTree::new(&[("", files(MAX_TREE_ENTRIES))]);
        let mut fetch = TreeFetch::new();
        block_on(collect_tree(&tree, None, &mut fetch)).unwrap();
        assert_eq!(fetch.entries.len(), MAX_TREE_ENTRIES);
        assert!(!fetch.truncated);
        // 1件超過すると上限分だけを返し、打ち切りを示す。
        let tree = FakeTree::new(&[("", files(MAX_TREE_ENTRIES + 1))]);
        let mut fetch = TreeFetch::new();
        block_on(collect_tree(&tree, None, &mut fetch)).unwrap();
        assert_eq!(fetch.entries.len(), MAX_TREE_ENTRIES);
        assert!(fetch.truncated);
    }
}
