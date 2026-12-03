use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Branch {
    pub(super) name: String,
    pub(super) oid: String,
}

pub(super) fn parse_branches(output: &str) -> Result<Vec<Branch>, String> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let fields = if fields.first() == Some(&"*") {
                &fields[1..]
            } else {
                &fields[..]
            };
            if fields.len() != 2 || !fields[1].bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("ブランチ一覧の形式を読み取れませんでした".into());
            }
            Ok(Branch {
                name: fields[0].into(),
                oid: fields[1].into(),
            })
        })
        .collect()
}

#[derive(Default)]
struct BranchTree {
    children: BTreeMap<String, BranchTree>,
    branch: Option<Branch>,
}
pub(super) enum BranchRow {
    Group {
        path: String,
        label: String,
        depth: usize,
        expanded: bool,
    },
    Branch {
        branch: Branch,
        label: String,
        depth: usize,
    },
}

pub(super) fn branch_rows(
    branches: &[Branch],
    query: &str,
    expanded_groups: &HashSet<String>,
) -> Vec<BranchRow> {
    let query = query.to_lowercase();
    let mut root = BranchTree::default();
    for branch in branches
        .iter()
        .filter(|branch| branch.name.to_lowercase().contains(&query))
    {
        let mut node = &mut root;
        for segment in branch.name.split('/') {
            node = node.children.entry(segment.into()).or_default();
        }
        node.branch = Some(branch.clone());
    }
    fn append(
        node: BranchTree,
        parent: &str,
        depth: usize,
        query: bool,
        expanded_groups: &HashSet<String>,
        rows: &mut Vec<BranchRow>,
    ) {
        let mut children = node.children.into_iter().collect::<Vec<_>>();
        children.sort_by_key(|(_, child)| child.branch.is_some());
        for (label, child) in children {
            let path = if parent.is_empty() {
                label.clone()
            } else {
                format!("{parent}/{label}")
            };
            if let Some(branch) = child.branch {
                rows.push(BranchRow::Branch {
                    branch,
                    label,
                    depth,
                });
            } else {
                let expanded = query || expanded_groups.contains(&path);
                rows.push(BranchRow::Group {
                    path: path.clone(),
                    label,
                    depth,
                    expanded,
                });
                if expanded {
                    append(child, &path, depth + 1, query, expanded_groups, rows);
                }
            }
        }
    }
    let mut rows = Vec::new();
    append(root, "", 0, !query.is_empty(), expanded_groups, &mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_branches_parse_group_collapse_and_search_without_losing_full_names() {
        let branches =
            parse_branches("* fix/menu abc1234\n  fix/headers/branch def5678\n  develop 123abcd\n")
                .unwrap();
        let mut expanded_groups = HashSet::new();
        let rows = branch_rows(&branches, "", &expanded_groups);
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            &rows[0],
            BranchRow::Group {
                expanded: false,
                ..
            }
        ));
        expanded_groups.insert("fix".into());
        let rows = branch_rows(&branches, "", &expanded_groups);
        assert_eq!(rows.len(), 4);
        assert!(matches!(&rows[0], BranchRow::Group { label, .. } if label == "fix"));
        assert!(matches!(&rows[3], BranchRow::Branch { branch, .. } if branch.name == "develop"));
        let rows = branch_rows(&branches, "HEADERS", &expanded_groups);
        assert_eq!(rows.len(), 3);
        assert!(
            matches!(&rows[2], BranchRow::Branch { branch, depth: 2, .. } if branch.name == "fix/headers/branch")
        );
        assert!(branch_rows(&branches, "missing", &expanded_groups).is_empty());
        assert!(parse_branches("not a valid branch row").is_err());
    }
}
