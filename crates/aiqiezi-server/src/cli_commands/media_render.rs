/*
  crates/aiqiezi-server/src/cli_commands/media_render.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::fmt::Write;

use crate::diagnostics::{
    ConsistencySummary, MediaListReport, MediaStatusReport, QueueSummary, StoreSummary,
};

use super::vfs_render::format_size;

pub fn format_media_status(report: &MediaStatusReport) -> String {
    let mut output = String::new();
    let _ = writeln!(
        output,
        "{} {} (build {})",
        report.name, report.version, report.build_date
    );
    let _ = writeln!(output, "{:<20} {}", "media:", report.media_dir);
    let _ = writeln!(output, "{:<20} {}", "media store:", report.media.status);
    let _ = writeln!(output, "{:<20} {}", "database:", report.database.status);
    match &report.database.migrations {
        Some(migrations) => {
            let _ = writeln!(
                output,
                "{:<20} {} (applied {}, pending {})",
                "migrations:", migrations.status, migrations.applied, migrations.pending
            );
        }
        None => {
            let _ = writeln!(output, "{:<20} -", "migrations:");
        }
    }

    let _ = writeln!(output);
    match &report.assets {
        Some(assets) => {
            let _ = writeln!(output, "assets:");
            let _ = writeln!(output, "  {:<20} {}", "total:", assets.total);
            let _ = writeln!(output, "  {:<20} {}", "complete:", assets.complete);
            let _ = writeln!(output, "  {:<20} {}", "pending:", assets.pending);
            let _ = writeln!(output, "  {:<20} {}", "downloading:", assets.downloading);
            let _ = writeln!(output, "  {:<20} {}", "failed:", assets.failed);
            let _ = writeln!(output, "  {:<20} {}", "missing:", assets.missing);
        }
        None => {
            let _ = writeln!(output, "{:<20} not configured", "assets:");
        }
    }

    let _ = writeln!(output);
    match &report.queue {
        Some(queue) => {
            format_queue(&mut output, queue);
        }
        None => {
            let _ = writeln!(output, "{:<20} not configured", "queue:");
        }
    }

    let _ = writeln!(output);
    format_store(&mut output, &report.store);

    let _ = writeln!(output);
    match &report.consistency {
        Some(consistency) => {
            format_consistency(&mut output, consistency);
        }
        None => {
            let _ = writeln!(output, "{:<20} not checked; use --deep", "consistency:");
        }
    }

    output
}

pub fn format_media_list(report: &MediaListReport) -> String {
    let mut output = String::new();
    let prefix = report
        .prefix
        .as_deref()
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or("*");
    let _ = writeln!(
        output,
        "{} tags: {} total, prefix \"{}\", limit {}",
        report.media_dir, report.total_matched, prefix, report.limit
    );

    if report.tags.is_empty() {
        let _ = writeln!(output, "(no matching tags)");
        return output;
    }

    let tag_width = report
        .tags
        .iter()
        .map(|tag| tag.name.len())
        .max()
        .unwrap_or(3)
        .max(3);
    let size_width = report
        .tags
        .iter()
        .map(|tag| {
            tag.size_bytes
                .map(format_size)
                .unwrap_or_else(|| "-".to_string())
                .len()
        })
        .max()
        .unwrap_or(4)
        .max(4);
    let blob_width = report
        .tags
        .iter()
        .map(|tag| tag.blob_status.len())
        .max()
        .unwrap_or(4)
        .max(4);
    let asset_width = report
        .tags
        .iter()
        .map(|tag| tag.asset_status.as_deref().unwrap_or("-").len())
        .max()
        .unwrap_or(5)
        .max(5);

    let _ = writeln!(
        output,
        "{:<tag_width$}  {:>size_width$}  {:<blob_width$}  {:<asset_width$}",
        "TAG", "SIZE", "BLOB", "ASSET"
    );
    for tag in &report.tags {
        let size = tag
            .size_bytes
            .map(format_size)
            .unwrap_or_else(|| "-".to_string());
        let asset = tag.asset_status.as_deref().unwrap_or("-");
        let _ = writeln!(
            output,
            "{:<tag_width$}  {:>size_width$}  {:<blob_width$}  {:<asset_width$}",
            tag.name, size, tag.blob_status, asset
        );
    }

    let _ = writeln!(output);
    if report.truncated {
        let _ = writeln!(
            output,
            "{} of {} tags shown; use --limit or --prefix to narrow",
            report.returned, report.total_matched
        );
    } else {
        let _ = writeln!(
            output,
            "{} of {} tags shown",
            report.returned, report.total_matched
        );
    }
    output
}

fn format_queue(output: &mut String, queue: &QueueSummary) {
    let _ = writeln!(output, "queue:");
    let _ = writeln!(output, "  {:<20} {}", "pending:", queue.pending);
    let _ = writeln!(output, "  {:<20} {}", "failed:", queue.failed);
    let _ = writeln!(output, "  {:<20} {}", "missing:", queue.missing);
    let _ = writeln!(output, "  {:<20} {}", "due now:", queue.due);
    let _ = writeln!(
        output,
        "  {:<20} {}",
        "oldest retry:",
        queue.oldest_next_attempt_at.as_deref().unwrap_or("-")
    );
    let _ = writeln!(
        output,
        "  {:<20} {}",
        "last error:",
        queue.last_error.as_deref().unwrap_or("-")
    );
}

fn format_store(output: &mut String, store: &StoreSummary) {
    let _ = writeln!(output, "store:");
    let _ = writeln!(output, "  {:<20} {}", "tags:", store.tags);
    let _ = writeln!(output, "  {:<20} {}", "blob tags:", store.blob_tags);
    match (
        store.stored_blobs,
        store.complete_blobs,
        store.incomplete_blobs,
        store.total_bytes,
    ) {
        (Some(stored), Some(complete), Some(incomplete), Some(total)) => {
            let _ = writeln!(output, "  {:<20} {}", "stored blobs:", stored);
            let _ = writeln!(output, "  {:<20} {}", "complete:", complete);
            let _ = writeln!(output, "  {:<20} {}", "incomplete:", incomplete);
            let _ = writeln!(
                output,
                "  {:<20} {} bytes ({})",
                "total size:",
                total,
                format_size(total)
            );
        }
        _ => {
            let _ = writeln!(output, "  {:<20} not requested; use --deep", "blob scan:");
        }
    }
}

fn format_consistency(output: &mut String, consistency: &ConsistencySummary) {
    let _ = writeln!(output, "consistency:");
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "database checked:",
        yes_no(consistency.database_checked)
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "complete assets:", consistency.complete_assets
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "complete assets missing:", consistency.complete_assets_missing_from_store
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "complete assets without tag:", consistency.complete_assets_without_blob_tag
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "size mismatches:", consistency.size_mismatches
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "blob tags missing from store:", consistency.blob_tags_missing_from_store
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "blob tags without asset:", consistency.blob_tags_without_asset
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "stored blobs without blob tag:", consistency.stored_blobs_without_blob_tag
    );
    let _ = writeln!(
        output,
        "  {:<34} {}",
        "consistent:",
        yes_no(consistency.consistent)
    );
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

#[cfg(test)]
mod tests {
    use super::{format_media_list, format_media_status};
    use crate::db::assets::AssetStatusCounts;
    use crate::diagnostics::{
        ConsistencySummary, DatabaseStatusView, HealthStatus, MediaListReport, MediaStatusReport,
        MediaTagEntry, MigrationsView, QueueSummary, StoreSummary,
    };

    fn status_report() -> MediaStatusReport {
        MediaStatusReport {
            name: "aiqiezi-server".to_string(),
            version: "0.7.0".to_string(),
            build_date: "20261203110000".to_string(),
            uptime_secs: 1,
            media_dir: "/data/media".to_string(),
            deep: true,
            media: HealthStatus {
                status: "ok".to_string(),
            },
            database: DatabaseStatusView {
                status: "ok".to_string(),
                migrations: Some(MigrationsView {
                    status: "current".to_string(),
                    applied: 4,
                    pending: 0,
                }),
            },
            assets: Some(AssetStatusCounts {
                total: 2,
                complete: 1,
                pending: 1,
                ..AssetStatusCounts::default()
            }),
            queue: Some(QueueSummary {
                pending: 1,
                failed: 0,
                missing: 0,
                due: 1,
                oldest_next_attempt_at: None,
                last_error: None,
            }),
            store: StoreSummary {
                tags: 2,
                blob_tags: 1,
                stored_blobs: Some(2),
                complete_blobs: Some(2),
                incomplete_blobs: Some(0),
                total_bytes: Some(2048),
            },
            consistency: Some(ConsistencySummary {
                database_checked: true,
                complete_assets: 1,
                complete_assets_missing_from_store: 0,
                complete_assets_without_blob_tag: 0,
                size_mismatches: 0,
                blob_tags_missing_from_store: 0,
                blob_tags_without_asset: 1,
                stored_blobs_without_blob_tag: 0,
                consistent: false,
            }),
        }
    }

    #[test]
    fn formats_media_status_sections() {
        let output = format_media_status(&status_report());
        assert!(output.contains("aiqiezi-server 0.7.0"));
        assert!(output.contains("migrations:"));
        assert!(output.contains("assets:"));
        assert!(output.contains("2.0 KiB"));
        assert!(output.contains("blob tags without asset:"));
        assert!(output
            .lines()
            .any(|line| line.contains("consistent:") && line.trim_end().ends_with("no")));
    }

    #[test]
    fn formats_media_list_and_truncation() {
        let report = MediaListReport {
            media_dir: "/data/media".to_string(),
            prefix: Some("blob:".to_string()),
            limit: 1,
            total_matched: 2,
            returned: 1,
            truncated: true,
            tags: vec![MediaTagEntry {
                name: "blob:abc".to_string(),
                hash: "abc".to_string(),
                format: "Raw".to_string(),
                size_bytes: Some(1024),
                blob_status: "complete".to_string(),
                asset_status: None,
            }],
        };
        let output = format_media_list(&report);
        assert!(output.contains("prefix \"blob:\""));
        assert!(output.contains("1.0 KiB"));
        assert!(output.contains("complete"));
        assert!(output.contains("1 of 2 tags shown"));
    }
}
