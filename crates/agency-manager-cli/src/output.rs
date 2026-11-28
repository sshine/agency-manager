//! Human-readable and JSON output.

use agency_manager_core::git::Upstream;
use agency_manager_core::install::{InstallReport, LinkState};
use agency_manager_core::ops::UpstreamGroup;
use agency_manager_core::registry::Origin;
use agency_manager_core::status::AssetStatus;
use unicode_width::UnicodeWidthStr;

use crate::color::Color;

pub fn print_statuses(statuses: &[AssetStatus], color: &Color) {
    let headers = ["KIND", "NAME", "ORIGIN", "LINK", "REV", "BEHIND", "PATH"];
    let rows: Vec<[String; 7]> = statuses
        .iter()
        .map(|status| {
            [
                status.kind.to_string(),
                name_label(status),
                origin_label(status).to_string(),
                link_label(&status.link).to_string(),
                short_rev(status),
                status.behind_label(),
                path_label(status),
            ]
        })
        .collect();

    let mut widths = headers.map(str::len);
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.width());
        }
    }

    println!(
        "{}  {}  {}  {}  {}  {}  {}",
        pad(headers[0], widths[0]),
        pad(headers[1], widths[1]),
        pad(headers[2], widths[2]),
        pad(headers[3], widths[3]),
        pad(headers[4], widths[4]),
        pad(headers[5], widths[5]),
        headers[6],
    );

    for row in &rows {
        println!(
            "{}  {}  {}  {}  {}  {}  {}",
            pad(&row[0], widths[0]),
            pad(&row[1], widths[1]),
            painted_cell(paint_origin(&row[2], color), &row[2], widths[2]),
            painted_cell(paint_link(&row[3], color), &row[3], widths[3]),
            pad(&row[4], widths[4]),
            painted_cell(paint_behind(&row[5], color), &row[5], widths[5]),
            row[6],
        );
    }
}

pub fn print_upstreams(groups: &[UpstreamGroup], color: &Color) {
    let headers = ["REPO", "ASSETS", "LINKED"];
    let rows: Vec<[String; 3]> = groups
        .iter()
        .map(|group| {
            [
                group.repo.clone(),
                group.asset_count().to_string(),
                group.linked_count().to_string(),
            ]
        })
        .collect();

    let mut widths = headers.map(str::len);
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.width());
        }
    }

    println!(
        "{}  {}  {}",
        pad(headers[0], widths[0]),
        pad(headers[1], widths[1]),
        headers[2],
    );
    for row in &rows {
        println!(
            "{}  {}  {}",
            pad(&row[0], widths[0]),
            pad(&row[1], widths[1]),
            color.green(&row[2]),
        );
    }
}

pub fn upstreams_json(groups: &[UpstreamGroup]) -> String {
    let values: Vec<serde_json::Value> = groups
        .iter()
        .map(|group| {
            let assets: Vec<serde_json::Value> = group
                .assets
                .iter()
                .map(|asset| {
                    serde_json::json!({
                        "kind": asset.kind.to_string(),
                        "id": asset.id,
                        "path": asset.path,
                        "link": link_label(&asset.link),
                        "asset": asset.is_asset,
                    })
                })
                .collect();
            serde_json::json!({
                "repo": group.repo,
                "assets": group.asset_count(),
                "linked": group.linked_count(),
                "entries": assets,
            })
        })
        .collect();
    serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string())
}

pub fn print_install_report(report: &InstallReport, color: &Color) {
    for name in &report.linked {
        println!("  {} {name}", color.green("linked"));
    }
    for name in &report.already {
        println!("  {} {name}", color.dim("ok"));
    }
    for name in &report.pruned {
        println!("  {} {name}", color.yellow("pruned"));
    }
    for name in &report.removed {
        println!("  {} {name}", color.yellow("unlinked"));
    }
    for conflict in &report.conflicts {
        eprintln!(
            "  {} {}/{}: {}",
            color.red("conflict"),
            conflict.kind,
            conflict.id,
            conflict.detail
        );
    }
}

pub fn statuses_json(statuses: &[AssetStatus]) -> String {
    let values: Vec<serde_json::Value> = statuses
        .iter()
        .map(|status| {
            let (repo, path, branch, rev) = match &status.origin {
                Origin::Vendored {
                    repo,
                    path,
                    branch,
                    rev,
                } => (
                    Some(repo.clone()),
                    Some(path.clone()),
                    Some(branch.clone()),
                    Some(rev.clone()),
                ),
                Origin::Repo {
                    repo,
                    path,
                    branch,
                    rev,
                    ..
                } => (
                    Some(repo.clone()),
                    Some(path.clone()),
                    branch.clone(),
                    rev.clone(),
                ),
                Origin::Authored => (None, None, None, None),
            };
            serde_json::json!({
                "kind": status.kind.to_string(),
                "id": status.id,
                "name": status.logical_name(),
                "source": status.source,
                "origin": origin_label(status),
                "registered": status.registered,
                "link": link_label(&status.link),
                "managed_path": status.managed_path.display().to_string(),
                "repo": repo,
                "path": path,
                "branch": branch,
                "rev": rev,
                "behind": match &status.upstream {
                    Some(Upstream::Behind { repo, path }) => Some((*repo, *path)),
                    _ => None,
                },
                "upstream": upstream_label(status.upstream.as_ref()),
                "description": status.description,
                "version": status.version,
                "note": status.note,
            })
        })
        .collect();
    serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string())
}

fn name_label(status: &AssetStatus) -> String {
    if status.logical_name() == status.id {
        status.id.clone()
    } else {
        format!("{} ({})", status.id, status.logical_name())
    }
}

fn upstream_label(upstream: Option<&Upstream>) -> &'static str {
    match upstream {
        Some(Upstream::Current) => "current",
        Some(Upstream::Behind { .. }) => "behind",
        Some(Upstream::Diverged) => "diverged",
        Some(Upstream::PathRemoved { .. }) => "path-removed",
        Some(Upstream::Unreachable) => "unreachable",
        Some(Upstream::Unknown(_)) => "unknown",
        None => "unchecked",
    }
}

fn origin_label(status: &AssetStatus) -> &'static str {
    if !status.registered {
        "unregistered"
    } else if status.is_repo() {
        if status.repo_error().is_some() {
            "faulty"
        } else if status.repo_status().is_some() {
            "empty"
        } else {
            "repo"
        }
    } else if status.is_vendored() {
        "vendored"
    } else {
        "authored"
    }
}

fn path_label(status: &AssetStatus) -> String {
    match &status.origin {
        Origin::Vendored { repo, path, .. } | Origin::Repo { repo, path, .. } => {
            if path == "." {
                repo.clone()
            } else {
                format!("{repo}:{path}")
            }
        }
        Origin::Authored => status.source.clone(),
    }
}

fn short_rev(status: &AssetStatus) -> String {
    match &status.origin {
        Origin::Vendored { rev, .. } => rev.chars().take(7).collect(),
        Origin::Repo { .. } | Origin::Authored => "-".to_string(),
    }
}

fn link_label(link: &LinkState) -> &'static str {
    match link {
        LinkState::Linked => "linked",
        LinkState::Unlinked => "unlinked",
        LinkState::Broken => "broken",
        LinkState::ForeignDir => "foreign-dir",
        LinkState::ForeignSymlink => "foreign-link",
    }
}

fn paint_origin(text: &str, color: &Color) -> String {
    match text {
        "vendored" => color.blue(text),
        "authored" => color.green(text),
        "repo" => color.yellow(text),
        "empty" => color.dim(text),
        "faulty" => color.red(text),
        "unregistered" => color.yellow(text),
        _ => text.to_string(),
    }
}

fn paint_link(text: &str, color: &Color) -> String {
    match text {
        "linked" => color.green(text),
        "unlinked" => color.yellow(text),
        "broken" | "foreign-dir" | "foreign-link" => color.red(text),
        _ => text.to_string(),
    }
}

fn paint_behind(text: &str, color: &Color) -> String {
    match text {
        "0/0" | "-" => color.dim(text),
        "?" | "unreachable" | "diverged" | "0/gone" => color.red(text),
        _ => {
            if text.ends_with("/0") {
                color.yellow(text)
            } else {
                color.red(text)
            }
        }
    }
}

fn pad(text: &str, width: usize) -> String {
    let current = text.width();
    if current >= width {
        text.to_string()
    } else {
        format!("{text}{}", " ".repeat(width - current))
    }
}

fn painted_cell(painted: String, plain: &str, width: usize) -> String {
    let current = plain.width();
    if current >= width {
        painted
    } else {
        format!("{painted}{}", " ".repeat(width - current))
    }
}
