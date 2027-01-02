use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use crate::analyzer::{ExtensionStat, FsNode, ScanReport};

const SNAPSHOT_MAGIC: &[u8; 4] = b"FBSN";
const SNAPSHOT_VERSION: u32 = 1;
const MAX_STRING_BYTES: usize = 64 * 1024;
const MAX_LIST_ITEMS: usize = 500_000;
const MAX_TREE_NODES: usize = 500_000;

fn write_u8<W: Write>(w: &mut W, v: u8) -> io::Result<()> {
    w.write_all(&[v])
}

fn write_bool<W: Write>(w: &mut W, v: bool) -> io::Result<()> {
    write_u8(w, u8::from(v))
}

fn write_u32<W: Write>(w: &mut W, v: u32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn write_u64<W: Write>(w: &mut W, v: u64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn write_f64<W: Write>(w: &mut W, v: f64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn write_str<W: Write>(w: &mut W, s: &str) -> io::Result<()> {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "snapshot string too large"))?;
    write_u32(w, len)?;
    w.write_all(bytes)
}

fn write_opt_str<W: Write>(w: &mut W, s: Option<&str>) -> io::Result<()> {
    match s {
        Some(v) => {
            write_u8(w, 1)?;
            write_str(w, v)
        }
        None => write_u8(w, 0),
    }
}

fn write_opt_u64<W: Write>(w: &mut W, v: Option<u64>) -> io::Result<()> {
    match v {
        Some(n) => {
            write_u8(w, 1)?;
            write_u64(w, n)
        }
        None => write_u8(w, 0),
    }
}

fn read_u8<R: Read>(r: &mut R) -> io::Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

fn read_bool<R: Read>(r: &mut R) -> io::Result<bool> {
    match read_u8(r)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid boolean in snapshot",
        )),
    }
}

fn read_u32<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64<R: Read>(r: &mut R) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_f64<R: Read>(r: &mut R) -> io::Result<f64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(f64::from_le_bytes(b))
}

fn read_str<R: Read>(r: &mut R) -> io::Result<String> {
    let len = read_u32(r)? as usize;
    if len > MAX_STRING_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot string exceeds max length",
        ));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf-8 in snapshot"))
}

fn read_opt_str<R: Read>(r: &mut R) -> io::Result<Option<String>> {
    match read_u8(r)? {
        0 => Ok(None),
        1 => Ok(Some(read_str(r)?)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid optional string tag",
        )),
    }
}

fn read_opt_u64<R: Read>(r: &mut R) -> io::Result<Option<u64>> {
    match read_u8(r)? {
        0 => Ok(None),
        1 => Ok(Some(read_u64(r)?)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid optional u64 tag",
        )),
    }
}

fn write_node_flags(node: &FsNode) -> u8 {
    u8::from(node.is_dir) | (u8::from(node.is_hidden) << 1) | (u8::from(node.is_system) << 2)
}

fn encode_tree<W: Write>(w: &mut W, root: &FsNode) -> io::Result<()> {
    let mut stack: Vec<&FsNode> = vec![root];
    let mut count = 0usize;

    while let Some(node) = stack.pop() {
        count += 1;
        if count > MAX_TREE_NODES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot tree exceeds node cap",
            ));
        }

        write_u8(w, write_node_flags(node))?;
        write_str(w, &node.name)?;
        write_str(w, &node.path)?;
        write_u64(w, node.allocated_bytes)?;
        write_u64(w, node.apparent_bytes)?;
        write_u64(w, node.file_count)?;
        write_u64(w, node.dir_count)?;
        write_u64(w, node.mtime_epoch)?;
        write_opt_str(w, node.extension.as_deref())?;

        let child_len = u32::try_from(node.children.len()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "snapshot child count overflow")
        })?;
        write_u32(w, child_len)?;

        // Push in reverse so pre-order matches `node.children` order on decode.
        for child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(())
}

struct DecodeFrame {
    node: FsNode,
    remaining_children: usize,
}

fn decode_tree<R: Read>(r: &mut R) -> io::Result<FsNode> {
    let mut frames: Vec<DecodeFrame> = Vec::new();
    let mut total_nodes = 0usize;

    loop {
        total_nodes += 1;
        if total_nodes > MAX_TREE_NODES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot tree exceeds decode node cap",
            ));
        }

        let flags = read_u8(r)?;
        if flags & !0b111 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid node flags in snapshot",
            ));
        }
        let name = read_str(r)?;
        let path = read_str(r)?;
        let allocated_bytes = read_u64(r)?;
        let apparent_bytes = read_u64(r)?;
        let file_count = read_u64(r)?;
        let dir_count = read_u64(r)?;
        let mtime_epoch = read_u64(r)?;
        let extension = read_opt_str(r)?;
        let child_count = read_u32(r)? as usize;
        if child_count > MAX_LIST_ITEMS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot child count exceeds cap",
            ));
        }

        let node = FsNode {
            name,
            path,
            is_dir: (flags & 0b001) != 0,
            allocated_bytes,
            apparent_bytes,
            file_count,
            dir_count,
            mtime_epoch,
            extension,
            is_hidden: (flags & 0b010) != 0,
            is_system: (flags & 0b100) != 0,
            children: Vec::with_capacity(child_count.min(64)),
        };

        frames.push(DecodeFrame {
            node,
            remaining_children: child_count,
        });

        // Collapse every completed frame up toward the root.
        while let Some(top) = frames.last() {
            if top.remaining_children > 0 {
                break;
            }
            let finished = frames.pop().expect("frame checked").node;
            if let Some(parent) = frames.last_mut() {
                parent.node.children.push(finished);
                parent.remaining_children -= 1;
            } else {
                return Ok(finished);
            }
        }
    }
}

pub fn encode_scan_snapshot<W: Write>(w: &mut W, report: &ScanReport) -> io::Result<()> {
    w.write_all(SNAPSHOT_MAGIC)?;
    write_u32(w, SNAPSHOT_VERSION)?;
    write_str(w, &report.root)?;
    write_opt_str(w, report.fs_type.as_deref())?;
    write_bool(w, report.one_file_system)?;
    write_u64(w, report.total_scanned_bytes)?;
    write_u64(w, report.total_apparent_bytes)?;
    write_opt_u64(w, report.fs_used_bytes)?;
    write_opt_u64(w, report.fs_total_bytes)?;
    write_opt_u64(w, report.unaccounted_bytes)?;
    write_u64(w, report.skipped_count)?;

    let skipped_len = u32::try_from(report.skipped_paths.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot skipped_paths overflow",
        )
    })?;
    write_u32(w, skipped_len)?;
    for p in &report.skipped_paths {
        write_str(w, p)?;
    }

    write_str(w, &report.scan_backend)?;
    write_opt_str(w, report.fallback_reason.as_deref())?;
    write_u64(w, report.elapsed_ms)?;

    let ext_len = u32::try_from(report.extensions.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "snapshot extensions overflow"))?;
    write_u32(w, ext_len)?;
    for ext in &report.extensions {
        write_str(w, &ext.extension)?;
        write_u64(w, ext.total_bytes)?;
        write_u64(w, ext.apparent_bytes)?;
        write_u64(w, ext.file_count)?;
        write_f64(w, ext.percentage)?;
    }

    encode_tree(w, &report.tree)?;
    w.flush()
}

pub fn decode_scan_snapshot<R: Read>(r: &mut R) -> io::Result<ScanReport> {
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != SNAPSHOT_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid snapshot magic header",
        ));
    }
    let version = read_u32(r)?;
    if version != SNAPSHOT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported snapshot version {version}"),
        ));
    }

    let root = read_str(r)?;
    let fs_type = read_opt_str(r)?;
    let one_file_system = read_bool(r)?;
    let total_scanned_bytes = read_u64(r)?;
    let total_apparent_bytes = read_u64(r)?;
    let fs_used_bytes = read_opt_u64(r)?;
    let fs_total_bytes = read_opt_u64(r)?;
    let unaccounted_bytes = read_opt_u64(r)?;
    let skipped_count = read_u64(r)?;

    let skipped_len = read_u32(r)? as usize;
    if skipped_len > MAX_LIST_ITEMS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot skipped_paths exceeds cap",
        ));
    }
    let mut skipped_paths = Vec::with_capacity(skipped_len.min(128));
    for _ in 0..skipped_len {
        skipped_paths.push(read_str(r)?);
    }

    let scan_backend = read_str(r)?;
    let fallback_reason = read_opt_str(r)?;
    let elapsed_ms = read_u64(r)?;

    let ext_len = read_u32(r)? as usize;
    if ext_len > MAX_LIST_ITEMS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot extensions exceeds cap",
        ));
    }
    let mut extensions = Vec::with_capacity(ext_len.min(128));
    for _ in 0..ext_len {
        extensions.push(ExtensionStat {
            extension: read_str(r)?,
            total_bytes: read_u64(r)?,
            apparent_bytes: read_u64(r)?,
            file_count: read_u64(r)?,
            percentage: read_f64(r)?,
        });
    }

    let tree = decode_tree(r)?;

    Ok(ScanReport {
        root,
        fs_type,
        one_file_system,
        total_scanned_bytes,
        total_apparent_bytes,
        fs_used_bytes,
        fs_total_bytes,
        unaccounted_bytes,
        skipped_count,
        skipped_paths,
        scan_backend,
        fallback_reason,
        elapsed_ms,
        tree,
        extensions,
    })
}

/// Atomically persists a `ScanReport` snapshot to `path` via a sibling `.tmp` file + rename.
pub fn save_scan_snapshot(path: &Path, report: &ScanReport) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("bin.tmp");
    {
        let file = File::create(&tmp_path)?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        encode_scan_snapshot(&mut writer, report)?;
        writer.into_inner()?.sync_all()?;
    }
    fs::rename(&tmp_path, path)
}

/// Loads a `ScanReport` snapshot from `path`, returning `Ok(None)` if missing or incompatible.
pub fn load_scan_snapshot(path: &Path) -> io::Result<Option<ScanReport>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    match decode_scan_snapshot(&mut reader) {
        Ok(report) => Ok(Some(report)),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> ScanReport {
        ScanReport {
            root: "/storage/emulated/0".to_string(),
            fs_type: Some("fuse".to_string()),
            one_file_system: true,
            total_scanned_bytes: 12_345,
            total_apparent_bytes: 10_000,
            fs_used_bytes: Some(50_000),
            fs_total_bytes: Some(128_000),
            unaccounted_bytes: Some(37_655),
            skipped_count: 2,
            skipped_paths: vec![
                "/storage/emulated/0/Android/data".to_string(),
                "/storage/emulated/0/Android/obb".to_string(),
            ],
            scan_backend: "android_posix".to_string(),
            fallback_reason: None,
            elapsed_ms: 421,
            extensions: vec![ExtensionStat {
                extension: "jpg".to_string(),
                total_bytes: 8_192,
                apparent_bytes: 7_500,
                file_count: 1,
                percentage: 66.36,
            }],
            tree: FsNode {
                name: "0".to_string(),
                path: "/storage/emulated/0".to_string(),
                is_dir: true,
                allocated_bytes: 12_345,
                apparent_bytes: 10_000,
                file_count: 2,
                dir_count: 2,
                mtime_epoch: 1_700_000_000,
                extension: None,
                is_hidden: false,
                is_system: false,
                children: vec![
                    FsNode {
                        name: "DCIM".to_string(),
                        path: "/storage/emulated/0/DCIM".to_string(),
                        is_dir: true,
                        allocated_bytes: 12_345,
                        apparent_bytes: 10_000,
                        file_count: 2,
                        dir_count: 0,
                        mtime_epoch: 1_700_000_000,
                        extension: None,
                        is_hidden: false,
                        is_system: false,
                        children: vec![
                            FsNode {
                                name: "IMG_日本語_2027.jpg".to_string(),
                                path: "/storage/emulated/0/DCIM/IMG_日本語_2027.jpg".to_string(),
                                is_dir: false,
                                allocated_bytes: 8_192,
                                apparent_bytes: 7_500,
                                file_count: 1,
                                dir_count: 0,
                                mtime_epoch: 1_700_000_000,
                                extension: Some("jpg".to_string()),
                                is_hidden: false,
                                is_system: false,
                                children: Vec::new(),
                            },
                            FsNode {
                                name: ".nomedia".to_string(),
                                path: "/storage/emulated/0/DCIM/.nomedia".to_string(),
                                is_dir: false,
                                allocated_bytes: 4_153,
                                apparent_bytes: 2_500,
                                file_count: 1,
                                dir_count: 0,
                                mtime_epoch: 1_699_999_999,
                                extension: None,
                                is_hidden: true,
                                is_system: false,
                                children: Vec::new(),
                            },
                        ],
                    },
                    FsNode {
                        name: "data".to_string(),
                        path: "/storage/emulated/0/Android/data".to_string(),
                        is_dir: true,
                        allocated_bytes: 0,
                        apparent_bytes: 0,
                        file_count: 0,
                        dir_count: 0,
                        mtime_epoch: 0,
                        extension: None,
                        is_hidden: false,
                        is_system: true,
                        children: Vec::new(),
                    },
                ],
            },
        }
    }

    #[test]
    fn android_snapshot_round_trip_and_corruption_handling() {
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("nested/scan_snapshot.bin");
        let report = sample_report();

        save_scan_snapshot(&snap_path, &report).unwrap();
        let loaded = load_scan_snapshot(&snap_path).unwrap().unwrap();
        assert_eq!(loaded.root, report.root);
        assert_eq!(loaded.total_scanned_bytes, report.total_scanned_bytes);
        assert_eq!(loaded.skipped_paths, report.skipped_paths);
        assert_eq!(loaded.extensions, report.extensions);
        assert_eq!(loaded.tree.children.len(), 2);
        assert_eq!(
            loaded.tree.children[0].children[0].name,
            "IMG_日本語_2027.jpg"
        );
        assert!(loaded.tree.children[0].children[1].is_hidden);
        assert!(loaded.tree.children[1].is_system);

        // Missing file returns None.
        assert!(load_scan_snapshot(&tmp.path().join("missing.bin"))
            .unwrap()
            .is_none());

        // Corrupt bytes return Ok(None) rather than panicking.
        let bad_path = tmp.path().join("bad.bin");
        fs::write(&bad_path, b"NOPE\x01\x00\x00\x00garbage").unwrap();
        assert!(load_scan_snapshot(&bad_path).unwrap().is_none());

        // Version mismatch returns Ok(None).
        let wrong_ver = tmp.path().join("wrong_ver.bin");
        let mut bytes = Vec::from(*SNAPSHOT_MAGIC);
        bytes.extend_from_slice(&999u32.to_le_bytes());
        fs::write(&wrong_ver, bytes).unwrap();
        assert!(load_scan_snapshot(&wrong_ver).unwrap().is_none());
    }
}
