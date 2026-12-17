use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::{Result, StorageError};
use crate::model::SnapperSnapshot;

#[derive(Debug, Deserialize)]
struct RawSnapperEntry {
    number: u64,
    #[serde(rename = "type")]
    snap_type: String,
    #[serde(rename = "pre-number", default)]
    pre_number: Option<u64>,
    #[serde(default)]
    date: String,
    #[serde(default)]
    user: String,
    #[serde(default)]
    cleanup: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    userdata: Option<BTreeMap<String, String>>,
}

fn is_pacman_snapshot(
    snap_type: &str,
    description: &str,
    userdata: &BTreeMap<String, String>,
) -> bool {
    let desc = description.to_ascii_lowercase();
    if desc.contains("pacman")
        || desc.contains("snap-pac")
        || desc.contains("paru")
        || desc.contains("yay")
    {
        return true;
    }
    if userdata.keys().any(|k| {
        let kl = k.to_ascii_lowercase();
        kl.contains("pacman") || kl.contains("snap-pac")
    }) {
        return true;
    }
    (snap_type == "pre" || snap_type == "post") && desc.contains("system update")
}

pub fn parse_snapper_json(
    config_filter: Option<&str>,
    json_str: &str,
) -> Result<Vec<SnapperSnapshot>> {
    let raw_map: BTreeMap<String, Vec<RawSnapperEntry>> =
        serde_json::from_str(json_str).map_err(|e| StorageError::Parse {
            context: "snapper JSON".to_string(),
            message: e.to_string(),
        })?;

    let mut snapshots = Vec::new();
    for (cfg_name, entries) in raw_map {
        if let Some(filter) = config_filter {
            if cfg_name != filter {
                continue;
            }
        }
        for entry in entries {
            let userdata = entry.userdata.unwrap_or_default();
            let is_pacman_hook =
                is_pacman_snapshot(&entry.snap_type, &entry.description, &userdata);
            snapshots.push(SnapperSnapshot {
                config: cfg_name.clone(),
                number: entry.number,
                snap_type: entry.snap_type,
                pre_number: entry.pre_number,
                date: entry.date,
                user: entry.user,
                cleanup: entry.cleanup,
                description: entry.description,
                userdata,
                is_pacman_hook,
            });
        }
    }
    Ok(snapshots)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPPER_FIXTURE: &str = r#"{
      "root": [
        {
          "number": 0,
          "type": "single",
          "pre-number": null,
          "date": "",
          "user": "root",
          "cleanup": "",
          "description": "current",
          "userdata": {}
        },
        {
          "number": 41,
          "type": "pre",
          "pre-number": null,
          "date": "2026-12-17 09:15:00",
          "user": "root",
          "cleanup": "number",
          "description": "pacman -Syu",
          "userdata": {"important": "yes"}
        },
        {
          "number": 42,
          "type": "post",
          "pre-number": 41,
          "date": "2026-12-17 09:16:12",
          "user": "root",
          "cleanup": "number",
          "description": "pacman -Syu",
          "userdata": {"important": "yes"}
        }
      ],
      "home": [
        {
          "number": 10,
          "type": "single",
          "date": "2026-12-17 08:00:00",
          "user": "metastab",
          "cleanup": "timeline",
          "description": "timeline",
          "userdata": null
        }
      ]
    }"#;

    #[test]
    fn parses_snapper_pre_post_pacman_snapshots() {
        let all = parse_snapper_json(None, SNAPPER_FIXTURE).expect("parse");
        assert_eq!(all.len(), 4);

        let root_only = parse_snapper_json(Some("root"), SNAPPER_FIXTURE).expect("parse root");
        assert_eq!(root_only.len(), 3);
        assert!(root_only[1].is_pacman_hook);
        assert_eq!(root_only[2].pre_number, Some(41));
        assert!(!root_only[0].is_pacman_hook);
    }
}
