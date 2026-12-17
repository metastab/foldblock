use crate::error::{Result, StorageError};
use crate::model::{BtrfsProfileUsage, BtrfsSubvolume, BtrfsUsage, CompsizeAlgo, CompsizeStats};

pub fn classify_cachyos_subvolume(path: &str) -> Option<String> {
    let normalized = path
        .trim()
        .trim_start_matches("<FS_TREE>/")
        .trim_start_matches('/');
    let role = match normalized {
        "@" => "cachyos:root",
        "@home" => "cachyos:home",
        "@root" => "cachyos:root-home",
        "@srv" => "cachyos:srv",
        "@cache" => "cachyos:cache",
        "@tmp" => "cachyos:tmp",
        "@log" => "cachyos:log",
        "@snapshots" | "@/.snapshots" | ".snapshots" => "snapper:root",
        other if other.contains("/.snapshots/") || other.starts_with("@snapshots/") => {
            "snapper:snapshot"
        }
        _ => return None,
    };
    Some(role.to_string())
}

pub fn parse_btrfs_subvolumes(output: &str) -> Result<Vec<BtrfsSubvolume>> {
    let mut subvols = Vec::new();
    for (idx, line) in output.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Format: ID 256 gen 1234 top level 5 path @
        // Or with -p/-c/-u flags, look up key tokens sequentially.
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 9 || tokens[0] != "ID" {
            return Err(StorageError::Parse {
                context: "btrfs subvolume list".to_string(),
                message: format!("unexpected line {}: {trimmed}", idx + 1),
            });
        }
        let id = tokens[1].parse::<u64>().map_err(|e| StorageError::Parse {
            context: "btrfs subvolume list".to_string(),
            message: format!("line {} invalid ID: {e}", idx + 1),
        })?;

        let gen = find_token_after(&tokens, "gen")
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| StorageError::Parse {
                context: "btrfs subvolume list".to_string(),
                message: format!("line {} missing gen", idx + 1),
            })?;

        let top_level = find_pair_after(&tokens, "top", "level")
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| StorageError::Parse {
                context: "btrfs subvolume list".to_string(),
                message: format!("line {} missing top level", idx + 1),
            })?;

        let path = extract_path_after_keyword(trimmed).ok_or_else(|| StorageError::Parse {
            context: "btrfs subvolume list".to_string(),
            message: format!("line {} missing path", idx + 1),
        })?;

        let cachyos_role = classify_cachyos_subvolume(&path);
        subvols.push(BtrfsSubvolume {
            id,
            gen,
            top_level,
            path,
            cachyos_role,
        });
    }
    Ok(subvols)
}

fn find_token_after<'a>(tokens: &'a [&'a str], key: &str) -> Option<&'a str> {
    tokens.windows(2).find(|w| w[0] == key).map(|w| w[1])
}

fn find_pair_after<'a>(tokens: &'a [&'a str], k1: &str, k2: &str) -> Option<&'a str> {
    tokens
        .windows(3)
        .find(|w| w[0] == k1 && w[1] == k2)
        .map(|w| w[2])
}

fn extract_path_after_keyword(line: &str) -> Option<String> {
    line.split_once(" path ")
        .map(|(_, rest)| rest.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn parse_btrfs_usage(mount_point: &str, output: &str) -> Result<BtrfsUsage> {
    let mut device_size_bytes = 0u64;
    let mut device_allocated_bytes = 0u64;
    let mut device_unallocated_bytes = 0u64;
    let mut used_bytes = 0u64;
    let mut free_estimated_bytes = 0u64;
    let mut data_ratio = None;
    let mut metadata_ratio = None;
    let mut global_reserve_bytes = None;
    let mut profiles = Vec::new();
    let mut found_overall = false;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Overall:") {
            if trimmed.starts_with("Overall:") {
                found_overall = true;
            }
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            let key = key.trim();
            let val = val.trim();
            match key {
                "Device size" => {
                    device_size_bytes = parse_u64_prefix(val)?;
                    found_overall = true;
                }
                "Device allocated" => device_allocated_bytes = parse_u64_prefix(val)?,
                "Device unallocated" => device_unallocated_bytes = parse_u64_prefix(val)?,
                "Used" => used_bytes = parse_u64_prefix(val)?,
                "Free (estimated)" => free_estimated_bytes = parse_u64_prefix(val)?,
                "Data ratio" => data_ratio = val.parse::<f64>().ok(),
                "Metadata ratio" => metadata_ratio = val.parse::<f64>().ok(),
                "Global reserve" => global_reserve_bytes = parse_u64_prefix(val).ok(),
                _ if key.starts_with("Data,")
                    || key.starts_with("Metadata,")
                    || key.starts_with("System,") =>
                {
                    if let Some((category, profile)) = key.split_once(',') {
                        if let Some((size_bytes, profile_used)) = parse_profile_sizes(val) {
                            profiles.push(BtrfsProfileUsage {
                                category: category.trim().to_string(),
                                profile: profile.trim().to_string(),
                                size_bytes,
                                used_bytes: profile_used,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if !found_overall {
        return Err(StorageError::Parse {
            context: "btrfs filesystem usage".to_string(),
            message: "missing Overall section".to_string(),
        });
    }

    Ok(BtrfsUsage {
        mount_point: mount_point.to_string(),
        device_size_bytes,
        device_allocated_bytes,
        device_unallocated_bytes,
        used_bytes,
        free_estimated_bytes,
        data_ratio,
        metadata_ratio,
        global_reserve_bytes,
        profiles,
    })
}

fn parse_u64_prefix(s: &str) -> Result<u64> {
    let token = s.split_whitespace().next().unwrap_or("");
    token.parse::<u64>().map_err(|e| StorageError::Parse {
        context: "btrfs filesystem usage".to_string(),
        message: format!("expected byte integer in `{s}`: {e}"),
    })
}

fn parse_profile_sizes(val: &str) -> Option<(u64, u64)> {
    // Example: "Size:401579442176, Used:320496893952 (79.81%)"
    let mut size_val = None;
    let mut used_val = None;
    for part in val.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("Size:") {
            size_val = rest.split_whitespace().next()?.parse::<u64>().ok();
        } else if let Some(rest) = p.strip_prefix("Used:") {
            used_val = rest.split_whitespace().next()?.parse::<u64>().ok();
        }
    }
    Some((size_val?, used_val?))
}

pub fn parse_compsize(mount_point: &str, output: &str) -> Result<CompsizeStats> {
    let mut processed_files = None;
    let mut algorithms = Vec::new();
    let mut total_algo: Option<CompsizeAlgo> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Type") || trimmed.starts_with("----") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Processed ") {
            if let Some(num) = rest.split_whitespace().next() {
                processed_files = num.parse::<u64>().ok();
            }
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 5 {
            let algo_name = cols[0];
            let ratio = cols[1].trim_end_matches('%').parse::<f64>().ok();
            let disk = parse_human_or_bytes(cols[2]);
            let uncomp = parse_human_or_bytes(cols[3]);
            let refd = parse_human_or_bytes(cols[4]);
            if let (Some(r), Some(d), Some(u), Some(rf)) = (ratio, disk, uncomp, refd) {
                let entry = CompsizeAlgo {
                    algorithm: algo_name.to_string(),
                    ratio_pct: r,
                    disk_usage_bytes: d,
                    uncompressed_bytes: u,
                    referenced_bytes: rf,
                };
                if algo_name.eq_ignore_ascii_case("TOTAL") {
                    total_algo = Some(entry);
                } else {
                    algorithms.push(entry);
                }
            }
        }
    }

    let total = total_algo.ok_or_else(|| StorageError::Parse {
        context: "compsize".to_string(),
        message: "missing TOTAL row".to_string(),
    })?;

    Ok(CompsizeStats {
        mount_point: mount_point.to_string(),
        processed_files,
        total_ratio_pct: total.ratio_pct,
        disk_usage_bytes: total.disk_usage_bytes,
        uncompressed_bytes: total.uncompressed_bytes,
        referenced_bytes: total.referenced_bytes,
        algorithms,
    })
}

pub fn parse_human_or_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Ok(v) = s.parse::<u64>() {
        return Some(v);
    }
    let split_idx = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num_str, unit_str) = s.split_at(split_idx);
    let num = num_str.parse::<f64>().ok()?;
    let mult: f64 = match unit_str.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "k" | "kib" | "kb" => 1024.0,
        "m" | "mib" | "mb" => 1024.0 * 1024.0,
        "g" | "gib" | "gb" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tib" | "tb" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BTRFS_SUBVOL_FIXTURE: &str = "\
ID 256 gen 14002 top level 5 path @
ID 257 gen 14003 top level 5 path @home
ID 258 gen 13999 top level 5 path @root
ID 259 gen 13800 top level 5 path @srv
ID 260 gen 14001 top level 5 path @cache
ID 261 gen 14001 top level 5 path @tmp
ID 262 gen 14004 top level 5 path @log
ID 263 gen 14000 top level 256 path @/.snapshots/42/snapshot
";

    const BTRFS_USAGE_FIXTURE: &str = "\
Overall:
    Device size:                 524288000000
    Device allocated:            420000000000
    Device unallocated:          104288000000
    Device missing:                         0
    Device slack:                           0
    Used:                        335544320000
    Free (estimated):            174000000000      (min: 121856000000)
    Free (statfs, df):           174000000000
    Data ratio:                          1.00
    Metadata ratio:                      1.00
    Global reserve:                 536870912      (used: 0)
    Multiple profiles:                     no

Data,single: Size:401579442176, Used:320496893952 (79.81%)
   /dev/nvme0n1p2  401579442176

Metadata,single: Size:17179869184, Used:14800000000 (86.15%)
   /dev/nvme0n1p2  17179869184

System,single: Size:33554432, Used:65536 (0.20%)
   /dev/nvme0n1p2   33554432
";

    const COMPSIZE_FIXTURE: &str = "\
Processed 412345 files, 298111 regular extents (412000 refs), 19234 inline.
Type       Perc     Disk Usage   Uncompressed Referenced
TOTAL       64%      180G         280G         295G
none       100%       50G          50G          52G
zstd        56%      130G         230G         243G
";

    #[test]
    fn parses_cachyos_subvolumes() {
        let subvols = parse_btrfs_subvolumes(BTRFS_SUBVOL_FIXTURE).expect("parse subvols");
        assert_eq!(subvols.len(), 8);
        assert_eq!(subvols[0].cachyos_role.as_deref(), Some("cachyos:root"));
        assert_eq!(subvols[1].cachyos_role.as_deref(), Some("cachyos:home"));
        assert_eq!(subvols[6].cachyos_role.as_deref(), Some("cachyos:log"));
        assert_eq!(subvols[7].cachyos_role.as_deref(), Some("snapper:snapshot"));
    }

    #[test]
    fn parses_btrfs_usage_and_compsize() {
        let usage = parse_btrfs_usage("/", BTRFS_USAGE_FIXTURE).expect("parse usage");
        assert_eq!(usage.device_size_bytes, 524_288_000_000);
        assert_eq!(usage.device_unallocated_bytes, 104_288_000_000);
        assert_eq!(usage.profiles.len(), 3);
        assert_eq!(usage.profiles[0].category, "Data");
        assert_eq!(usage.profiles[0].profile, "single");

        let comp = parse_compsize("/", COMPSIZE_FIXTURE).expect("parse compsize");
        assert_eq!(comp.processed_files, Some(412345));
        assert_eq!(comp.total_ratio_pct, 64.0);
        assert_eq!(comp.algorithms.len(), 2);
        assert_eq!(comp.algorithms[1].algorithm, "zstd");
    }
}
