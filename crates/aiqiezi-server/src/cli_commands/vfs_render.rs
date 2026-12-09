/*
  crates/aiqiezi-server/src/cli_commands/vfs_render.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::HashMap;
use std::fmt::Write;

use aiqiezi_proto::{VfsCountResult, VfsEntry, VfsListResult, VfsTreeEntry, VfsTreeResult};

pub fn format_ls(result: &VfsListResult) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "{}", result.path);

    if result.entries.is_empty() {
        let _ = writeln!(output, "(empty)");
    }

    let path_width = result
        .entries
        .iter()
        .map(|entry| entry.path.len())
        .max()
        .unwrap_or(0);
    let size_width = result
        .entries
        .iter()
        .filter_map(|entry| {
            entry
                .asset
                .as_ref()
                .map(|asset| format_size(asset.size_bytes).len())
        })
        .max()
        .unwrap_or(0);

    let mut directories = 0usize;
    let mut files = 0usize;
    for entry in &result.entries {
        if entry.kind == "folder" {
            directories += 1;
            let _ = writeln!(output, "d  {}", entry.path);
        } else {
            files += 1;
            let size = entry
                .asset
                .as_ref()
                .map(|asset| format_size(asset.size_bytes))
                .unwrap_or_else(|| "-".to_string());
            let status = entry
                .asset
                .as_ref()
                .map(|asset| asset.storage_status.as_str())
                .unwrap_or("-");
            let _ = writeln!(
                output,
                "f  {:<path_width$}  {:>size_width$}  {}",
                entry.path, size, status
            );
        }
    }

    let _ = writeln!(output);
    let _ = writeln!(
        output,
        "{} {}, {} {}",
        directories,
        plural(directories, "directory", "directories"),
        files,
        plural(files, "file", "files")
    );
    if result.truncated {
        match &result.next_cursor {
            Some(cursor) => {
                let _ = writeln!(output, "more entries available; use --cursor {cursor}");
            }
            None => {
                let _ = writeln!(output, "more entries available");
            }
        }
    }
    output
}

pub fn format_tree(result: &VfsTreeResult, ascii: bool) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "{}", result.path);

    let mut children: HashMap<String, Vec<&VfsTreeEntry>> = HashMap::new();
    for entry in &result.entries {
        if entry.depth == 0 && entry.path == result.path {
            continue;
        }
        children
            .entry(parent_path(&entry.path))
            .or_default()
            .push(entry);
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|left, right| left.path.cmp(&right.path));
    }

    write_children(&mut output, &result.path, "", &children, ascii);

    let directories = result
        .entries
        .iter()
        .filter(|entry| entry.kind == "folder")
        .count();
    let files = result
        .entries
        .iter()
        .filter(|entry| entry.kind == "file")
        .count();
    let _ = writeln!(output);
    let _ = writeln!(
        output,
        "{} {}, {} {}",
        directories,
        plural(directories, "directory", "directories"),
        files,
        plural(files, "file", "files")
    );
    if result.truncated {
        let _ = writeln!(
            output,
            "tree truncated at {} entries; use --depth or --max-nodes",
            result.entries.len()
        );
    }
    output
}

pub fn format_stat(entry: &VfsEntry) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "{:<16} {}", "path:", entry.path);
    let _ = writeln!(output, "{:<16} {}", "kind:", entry.kind);
    let _ = writeln!(output, "{:<16} {}", "id:", entry.id);
    if entry.virtual_root {
        let _ = writeln!(output, "{:<16} yes", "virtual root:");
    }
    if let Some(asset) = &entry.asset {
        let _ = writeln!(output, "{:<16} {}", "asset id:", asset.id);
        let _ = writeln!(output, "{:<16} {}", "content hash:", asset.content_hash);
        let _ = writeln!(
            output,
            "{:<16} {} bytes ({})",
            "size:",
            asset.size_bytes,
            format_size(asset.size_bytes)
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "mime type:",
            asset.mime_type.as_deref().unwrap_or("-")
        );
        let _ = writeln!(output, "{:<16} {}", "storage:", asset.storage_status);
        let _ = writeln!(
            output,
            "{:<16} {}",
            "downloaded at:",
            asset.downloaded_at.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "captured at:",
            asset.captured_at.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "captured source:",
            asset.captured_at_source.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "source created:",
            asset.source_created_at.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "source modified:",
            asset.source_modified_at.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "search time:",
            asset.search_time.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            output,
            "{:<16} {}",
            "time source:",
            asset.time_source.as_deref().unwrap_or("-")
        );
    }
    output
}

pub fn format_count(result: &VfsCountResult) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "{:<12} {}", "path:", result.path);
    let _ = writeln!(output, "{:<12} {}", "folders:", result.folders);
    let _ = writeln!(output, "{:<12} {}", "files:", result.files);
    let _ = writeln!(
        output,
        "{:<12} {} bytes ({})",
        "total size:",
        result.total_bytes,
        format_size(result.total_bytes)
    );
    output
}

fn write_children(
    output: &mut String,
    parent: &str,
    prefix: &str,
    children: &HashMap<String, Vec<&VfsTreeEntry>>,
    ascii: bool,
) {
    let Some(siblings) = children.get(parent) else {
        return;
    };
    for (index, entry) in siblings.iter().enumerate() {
        let last = index + 1 == siblings.len();
        let branch = match (ascii, last) {
            (true, true) => "`-- ",
            (true, false) => "|-- ",
            (false, true) => "└── ",
            (false, false) => "├── ",
        };
        let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
        let suffix = if entry.kind == "folder" { "/" } else { "" };
        let _ = writeln!(output, "{prefix}{branch}{name}{suffix}");

        let continuation = match (ascii, last) {
            (true, true) => "    ",
            (true, false) => "|   ",
            (false, true) => "    ",
            (false, false) => "│   ",
        };
        write_children(
            output,
            &entry.path,
            &format!("{prefix}{continuation}"),
            children,
            ascii,
        );
    }
}

fn parent_path(path: &str) -> String {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
    }
}

fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 {
        singular
    } else {
        plural
    }
}

pub fn format_size(size: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;

    if size >= TIB {
        format!("{:.1} TiB", size as f64 / TIB as f64)
    } else if size >= GIB {
        format!("{:.1} GiB", size as f64 / GIB as f64)
    } else if size >= MIB {
        format!("{:.1} MiB", size as f64 / MIB as f64)
    } else if size >= KIB {
        format!("{:.1} KiB", size as f64 / KIB as f64)
    } else {
        format!("{size} B")
    }
}

#[cfg(test)]
mod tests {
    use super::{format_count, format_ls, format_size, format_stat, format_tree};
    use aiqiezi_proto::{
        VfsAssetInfo, VfsCountResult, VfsEntry, VfsListResult, VfsTreeEntry, VfsTreeResult,
    };

    fn entry(path: &str, kind: &str, size: Option<u64>) -> VfsEntry {
        VfsEntry {
            id: "id".to_string(),
            parent_id: None,
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            path: path.to_string(),
            kind: kind.to_string(),
            asset: size.map(|size| VfsAssetInfo {
                id: "asset".to_string(),
                content_hash: "00".repeat(32),
                size_bytes: size,
                mime_type: Some("image/jpeg".to_string()),
                storage_status: "complete".to_string(),
                downloaded_at: None,
                captured_at: None,
                captured_at_source: None,
                source_created_at: None,
                source_modified_at: None,
                search_time: None,
                time_source: None,
            }),
            virtual_root: false,
        }
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1024), "1.0 KiB");
        assert_eq!(format_size(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn formats_ls_with_directories_and_files() {
        let result = VfsListResult {
            path: "/2024".to_string(),
            entries: vec![
                entry("/2024/trip", "folder", None),
                entry("/2024/photo.jpg", "file", Some(2048)),
            ],
            next_cursor: None,
            truncated: false,
        };
        let output = format_ls(&result);
        assert!(output.contains("d  /2024/trip"));
        assert!(output.contains("f  /2024/photo.jpg"));
        assert!(output.contains("2.0 KiB"));
        assert!(output.contains("1 directory, 1 file"));
    }

    #[test]
    fn formats_unicode_and_ascii_trees() {
        let result = VfsTreeResult {
            path: "/".to_string(),
            max_depth: 3,
            dirs_only: false,
            entries: vec![
                VfsTreeEntry {
                    path: "/2024".to_string(),
                    kind: "folder".to_string(),
                    depth: 1,
                    size_bytes: None,
                    storage_status: None,
                },
                VfsTreeEntry {
                    path: "/2024/photo.jpg".to_string(),
                    kind: "file".to_string(),
                    depth: 2,
                    size_bytes: Some(1),
                    storage_status: Some("complete".to_string()),
                },
            ],
            truncated: false,
        };
        let unicode = format_tree(&result, false);
        assert!(unicode.contains("└── 2024/"));
        assert!(unicode.contains("    └── photo.jpg"));
        let ascii = format_tree(&result, true);
        assert!(ascii.contains("`-- 2024/"));
    }

    #[test]
    fn formats_stat_and_count() {
        let stat = format_stat(&entry("/photo.jpg", "file", Some(1024)));
        assert!(stat.contains("path:"));
        assert!(stat.contains("1.0 KiB"));
        let count = format_count(&VfsCountResult {
            path: "/".to_string(),
            folders: 2,
            files: 3,
            total_bytes: 1024,
        });
        assert!(count.contains("folders:"));
        assert!(count.contains("1.0 KiB"));
    }
}
