use serde::de::{self, Deserializer};
use serde::Deserialize;

use crate::error::{Result, StorageError};
use crate::model::BlockDevice;

pub const LSBLK_COLUMNS: &str =
    "NAME,KNAME,PATH,UUID,PARTUUID,FSTYPE,FSVER,LABEL,MOUNTPOINTS,SIZE,FSUSED,FSAVAIL,RM,RO,TYPE,TRAN,MODEL,SERIAL";

#[derive(Debug, Deserialize)]
struct RawLsblkOutput {
    #[serde(default)]
    blockdevices: Vec<RawBlockDevice>,
}

#[derive(Debug, Deserialize)]
struct RawBlockDevice {
    name: String,
    kname: Option<String>,
    path: Option<String>,
    uuid: Option<String>,
    partuuid: Option<String>,
    fstype: Option<String>,
    fsver: Option<String>,
    label: Option<String>,
    #[serde(default)]
    mountpoints: Vec<Option<String>>,
    mountpoint: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64")]
    size: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64")]
    fsused: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64")]
    fsavail: Option<u64>,
    #[serde(default, deserialize_with = "de_bool")]
    rm: bool,
    #[serde(default, deserialize_with = "de_bool")]
    ro: bool,
    #[serde(rename = "type")]
    dev_type: Option<String>,
    tran: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    #[serde(default)]
    children: Vec<RawBlockDevice>,
}

fn de_opt_u64<'de, D>(deserializer: D) -> std::result::Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Num(u64),
        Str(String),
        Null,
    }
    match Option::<NumOrStr>::deserialize(deserializer)? {
        None | Some(NumOrStr::Null) => Ok(None),
        Some(NumOrStr::Num(n)) => Ok(Some(n)),
        Some(NumOrStr::Str(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                trimmed
                    .parse::<u64>()
                    .map(Some)
                    .map_err(|_| de::Error::custom(format!("invalid u64 string: {s}")))
            }
        }
    }
}

fn de_bool<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrIntOrStr {
        Bool(bool),
        Int(u64),
        Str(String),
        Null,
    }
    match Option::<BoolOrIntOrStr>::deserialize(deserializer)? {
        None | Some(BoolOrIntOrStr::Null) => Ok(false),
        Some(BoolOrIntOrStr::Bool(b)) => Ok(b),
        Some(BoolOrIntOrStr::Int(n)) => Ok(n != 0),
        Some(BoolOrIntOrStr::Str(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Ok(true),
            "0" | "false" | "no" | "" => Ok(false),
            other => Err(de::Error::custom(format!("invalid bool value: {other}"))),
        },
    }
}

fn convert_raw(raw: RawBlockDevice) -> BlockDevice {
    let mut mountpoints: Vec<String> = raw
        .mountpoints
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    if mountpoints.is_empty() {
        if let Some(mp) = raw.mountpoint.filter(|s| !s.is_empty()) {
            mountpoints.push(mp);
        }
    }
    let kname = raw.kname.unwrap_or_else(|| raw.name.clone());
    let path = raw.path.unwrap_or_else(|| format!("/dev/{}", raw.name));

    BlockDevice {
        name: raw.name,
        kname,
        path,
        uuid: raw.uuid.filter(|s| !s.is_empty()),
        partuuid: raw.partuuid.filter(|s| !s.is_empty()),
        fstype: raw.fstype.filter(|s| !s.is_empty()),
        fsver: raw.fsver.filter(|s| !s.is_empty()),
        label: raw.label.filter(|s| !s.is_empty()),
        mountpoints,
        size: raw.size,
        fsused: raw.fsused,
        fsavail: raw.fsavail,
        rm: raw.rm,
        ro: raw.ro,
        dev_type: raw.dev_type.unwrap_or_else(|| "unknown".to_string()),
        tran: raw.tran.filter(|s| !s.is_empty()),
        model: raw
            .model
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        serial: raw
            .serial
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        children: raw.children.into_iter().map(convert_raw).collect(),
    }
}

pub fn parse_lsblk_json(json_str: &str) -> Result<Vec<BlockDevice>> {
    let parsed: RawLsblkOutput =
        serde_json::from_str(json_str).map_err(|e| StorageError::Parse {
            context: "lsblk JSON".to_string(),
            message: e.to_string(),
        })?;
    Ok(parsed.blockdevices.into_iter().map(convert_raw).collect())
}

pub fn flatten_devices(devices: &[BlockDevice]) -> Vec<&BlockDevice> {
    fn walk<'a>(devs: &'a [BlockDevice], out: &mut Vec<&'a BlockDevice>) {
        for d in devs {
            out.push(d);
            walk(&d.children, out);
        }
    }
    let mut out = Vec::new();
    walk(devices, &mut out);
    out
}

pub fn filter_removable_devices(devices: &[BlockDevice]) -> Vec<BlockDevice> {
    fn has_removable_or_usb(dev: &BlockDevice) -> bool {
        dev.rm
            || dev.tran.as_deref() == Some("usb")
            || dev.children.iter().any(has_removable_or_usb)
    }

    devices
        .iter()
        .filter(|d| has_removable_or_usb(d))
        .cloned()
        .collect()
}

#[cfg(target_os = "linux")]
pub fn read_lsblk_devices() -> Result<Vec<BlockDevice>> {
    let output = std::process::Command::new("/usr/bin/lsblk")
        .args(["-J", "-b", "-o", LSBLK_COLUMNS])
        .output()?;
    if !output.status.success() {
        return Err(StorageError::CommandFailed {
            program: "lsblk".to_string(),
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_lsblk_json(&stdout)
}

#[cfg(target_os = "windows")]
pub fn read_lsblk_devices() -> Result<Vec<BlockDevice>> {
    crate::windows::read_windows_devices()
}

#[cfg(target_os = "android")]
pub fn read_lsblk_devices() -> Result<Vec<BlockDevice>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_LSBLK: &str = r#"{
       "blockdevices": [
          {
             "name": "nvme0n1",
             "kname": "nvme0n1",
             "path": "/dev/nvme0n1",
             "uuid": null,
             "partuuid": null,
             "fstype": null,
             "fsver": null,
             "label": null,
             "mountpoints": [],
             "size": 1000204886016,
             "fsused": null,
             "fsavail": null,
             "rm": false,
             "ro": false,
             "type": "disk",
             "tran": "nvme",
             "model": "Samsung SSD 990 PRO 1TB",
             "serial": "S6Z2NJ0T123456",
             "children": [
                {
                   "name": "nvme0n1p1",
                   "kname": "nvme0n1p1",
                   "path": "/dev/nvme0n1p1",
                   "uuid": "C23A-1BDA",
                   "partuuid": "cd1411dd-6ff4-4b6a-b989-98a7a46cceb8",
                   "fstype": "vfat",
                   "fsver": "FAT32",
                   "label": "EFI",
                   "mountpoints": ["/boot"],
                   "size": 536870912,
                   "fsused": 148897792,
                   "fsavail": 387973120,
                   "rm": false,
                   "ro": false,
                   "type": "part",
                   "tran": "nvme",
                   "model": null,
                   "serial": null
                },
                {
                   "name": "nvme0n1p2",
                   "kname": "nvme0n1p2",
                   "path": "/dev/nvme0n1p2",
                   "uuid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
                   "partuuid": "11111111-2222-3333-4444-555555555555",
                   "fstype": "crypto_LUKS",
                   "fsver": "2",
                   "label": "cachyos-crypt",
                   "mountpoints": [],
                   "size": 999666966528,
                   "fsused": null,
                   "fsavail": null,
                   "rm": false,
                   "ro": false,
                   "type": "part",
                   "tran": "nvme",
                   "model": null,
                   "serial": null,
                   "children": [
                      {
                         "name": "cryptroot",
                         "kname": "dm-0",
                         "path": "/dev/mapper/cryptroot",
                         "uuid": "99999999-8888-7777-6666-555555555555",
                         "partuuid": null,
                         "fstype": "btrfs",
                         "fsver": null,
                         "label": "cachyos",
                         "mountpoints": ["/", "/home", "/var/log"],
                         "size": 999650189312,
                         "fsused": "335544320000",
                         "fsavail": "664105869312",
                         "rm": 0,
                         "ro": "0",
                         "type": "crypt",
                         "tran": null,
                         "model": null,
                         "serial": null
                      }
                   ]
                }
             ]
          },
          {
             "name": "sda",
             "kname": "sda",
             "path": "/dev/sda",
             "uuid": null,
             "partuuid": null,
             "fstype": null,
             "fsver": null,
             "label": null,
             "mountpoints": [],
             "size": 64023257088,
             "fsused": null,
             "fsavail": null,
             "rm": true,
             "ro": false,
             "type": "disk",
             "tran": "usb",
             "model": "SanDisk Extreme",
             "serial": "4C53000123",
             "children": []
          }
       ]
    }"#;

    #[test]
    fn parses_nvme_luks2_btrfs_and_usb() {
        let devs = parse_lsblk_json(FIXTURE_LSBLK).expect("parse lsblk");
        assert_eq!(devs.len(), 2);
        let flat = flatten_devices(&devs);
        assert_eq!(flat.len(), 5);

        let crypt = flat.iter().find(|d| d.name == "cryptroot").unwrap();
        assert_eq!(crypt.fstype.as_deref(), Some("btrfs"));
        assert_eq!(crypt.fsused, Some(335544320000));
        assert_eq!(crypt.mountpoints, vec!["/", "/home", "/var/log"]);
        assert!(!crypt.rm);

        let removable = filter_removable_devices(&devs);
        assert_eq!(removable.len(), 1);
        assert_eq!(removable[0].name, "sda");
    }
}
