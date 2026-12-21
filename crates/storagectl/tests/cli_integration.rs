use std::process::Command;

use serde_json::Value;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_storagectl")
}

#[test]
fn help_exits_zero() {
    let out = Command::new(bin())
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("storagectl"));
    assert!(stdout.contains("status"));
    assert!(stdout.contains("device"));
    assert!(stdout.contains("btrfs"));
    assert!(stdout.contains("snap"));
    assert!(stdout.contains("clean"));
}

#[test]
fn status_json_has_schema_version_one() {
    let out = Command::new(bin())
        .args(["status", "--no-daemon", "--json"])
        .output()
        .expect("run status --json");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let val: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(val["schema_version"], 1);
    assert!(val["data"]["mounts"].is_array());
}

#[test]
fn status_waybar_has_required_fields() {
    let out = Command::new(bin())
        .args(["status", "--no-daemon", "--format", "waybar"])
        .output()
        .expect("run status --format waybar");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let val: Value = serde_json::from_slice(&out.stdout).expect("valid waybar JSON");
    assert!(val["text"].is_string());
    assert!(val["tooltip"].is_string());
    assert!(val["percentage"].is_u64());
    let cls = val["class"].as_str().expect("class string");
    assert!(["ok", "warning", "critical", "busy"].contains(&cls));
}

#[test]
fn invalid_plan_digest_exits_with_code_four() {
    let out = Command::new(bin())
        .args([
            "clean",
            "apply",
            "--plan",
            "not-a-valid-digest",
            "--yes",
            "--json",
        ])
        .output()
        .expect("run clean apply invalid plan");
    assert_eq!(out.status.code(), Some(4));
    let err_val: Value = serde_json::from_slice(&out.stderr).expect("json error on stderr");
    assert_eq!(err_val["schema_version"], 1);
    assert_eq!(err_val["error"]["code"], "PLAN_INVALID");
}

#[test]
fn snapshot_zero_delete_is_blocked_with_code_four() {
    let out = Command::new(bin())
        .args(["snap", "delete", "0", "--json"])
        .output()
        .expect("run snap delete 0");
    assert_eq!(out.status.code(), Some(4));
    let err_val: Value = serde_json::from_slice(&out.stderr).expect("json error on stderr");
    assert_eq!(err_val["error"]["code"], "GUARDRAIL_BLOCKED");
}

#[test]
fn invalid_cli_args_exit_with_code_two() {
    let out = Command::new(bin())
        .args(["clean", "scan", "--targets", "unknown_target", "--json"])
        .output()
        .expect("run invalid target");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn analyze_json_and_top_files_and_by_ext() {
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    for i in 1..=7u64 {
        let name = if i % 2 == 0 {
            format!("file_{i}.tar.zst")
        } else {
            format!("file_{i}.bin")
        };
        std::fs::write(sub.join(name), vec![b'x'; (i * 1024) as usize]).unwrap();
    }
    let root_str = tmp.path().to_str().unwrap();

    // 1. Default analyze --json
    let out = Command::new(bin())
        .args([
            "analyze",
            root_str,
            "--no-daemon",
            "--apparent-size",
            "--json",
        ])
        .output()
        .expect("run analyze json");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let val: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(val["schema_version"], 1);
    assert_eq!(val["data"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(val["data"]["entries"][0]["name"], "sub");

    // 2. --type files --flat --top 5 descending
    let out_top = Command::new(bin())
        .args([
            "analyze",
            root_str,
            "--no-daemon",
            "--apparent-size",
            "--type",
            "files",
            "--flat",
            "--top",
            "5",
            "--json",
        ])
        .output()
        .expect("run analyze top 5");
    assert!(out_top.status.success());
    let top_val: Value = serde_json::from_slice(&out_top.stdout).expect("valid JSON");
    let entries = top_val["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0]["name"], "file_7.bin");
    assert_eq!(entries[0]["apparent_bytes"], 7 * 1024);
    assert_eq!(entries[4]["name"], "file_3.bin");
    assert_eq!(entries[4]["apparent_bytes"], 3 * 1024);

    // 3. --by-ext --json
    let out_ext = Command::new(bin())
        .args([
            "analyze",
            root_str,
            "--no-daemon",
            "--apparent-size",
            "--by-ext",
            "--json",
        ])
        .output()
        .expect("run analyze by-ext");
    assert!(out_ext.status.success());
    let ext_val: Value = serde_json::from_slice(&out_ext.stdout).expect("valid JSON");
    let exts = ext_val["data"]["extensions"].as_array().unwrap();
    assert_eq!(exts.len(), 2);
    // .bin = 1+3+5+7 = 16 KiB; .tar.zst = 2+4+6 = 12 KiB
    assert_eq!(exts[0]["extension"], ".bin");
    assert_eq!(exts[0]["apparent_bytes"], 16 * 1024);
    assert_eq!(exts[1]["extension"], ".tar.zst");
    assert_eq!(exts[1]["apparent_bytes"], 12 * 1024);
}

#[test]
fn app_list_json_and_protected_remove_guardrail() {
    #[cfg(target_os = "linux")]
    {
        let xdg_dir = tempfile::tempdir().expect("temp xdg dir");
        let apps_dir = xdg_dir.path().join("applications");
        std::fs::create_dir_all(&apps_dir).expect("create applications dir");
        std::fs::write(
            apps_dir.join("foldblock-ci-test.desktop"),
            "[Desktop Entry]\nType=Application\nName=Foldblock CI Test\nExec=/usr/bin/true\n",
        )
        .expect("write dummy desktop entry");

        let out = Command::new(bin())
            .env("XDG_DATA_HOME", xdg_dir.path())
            .args(["app", "list", "--all", "--json"])
            .output()
            .expect("run app list --all --json");
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let val: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
        assert_eq!(val["schema_version"], 1);
        let arr = val["data"].as_array().expect("data array");
        assert!(
            !arr.is_empty(),
            "expected seeded local desktop entry in app list"
        );
        assert!(arr.iter().any(|a| a["name"] == "Foldblock CI Test"));

        let has_pacman = std::path::Path::new("/var/lib/pacman/local").is_dir();
        if has_pacman {
            assert!(
                arr.iter()
                    .any(|a| a["source"] == "pacman_repo" || a["source"] == "aur_foreign"),
                "expected installed Arch packages when /var/lib/pacman/local is present"
            );
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let out = Command::new(bin())
            .args(["app", "list", "--all", "--json"])
            .output()
            .expect("run app list --all --json");
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let val: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
        assert_eq!(val["schema_version"], 1);
        assert!(val["data"].is_array());
    }

    let rm_out = Command::new(bin())
        .args(["app", "remove", "systemd", "--yes", "--json"])
        .output()
        .expect("run app remove systemd");
    assert_eq!(
        rm_out.status.code(),
        Some(4),
        "stderr: {}",
        String::from_utf8_lossy(&rm_out.stderr)
    );
    let err_val: Value = serde_json::from_slice(&rm_out.stderr).expect("json error on stderr");
    assert_eq!(err_val["error"]["code"], "GUARDRAIL_BLOCKED");
}

#[test]
fn foldblock_tui_symlink_exits_zero_on_help() {
    let dir = tempfile::tempdir().expect("temp dir");
    #[cfg(unix)]
    let tui_bin = {
        let p = dir.path().join("foldblock-tui");
        std::os::unix::fs::symlink(bin(), &p).expect("symlink foldblock-tui");
        p
    };
    #[cfg(windows)]
    let tui_bin = {
        let p = dir.path().join("foldblock-tui.exe");
        std::fs::copy(bin(), &p).expect("copy foldblock-tui.exe");
        p
    };

    let out = Command::new(&tui_bin)
        .arg("--help")
        .output()
        .expect("run foldblock-tui --help");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("foldblock-tui"));
    assert!(stdout.contains("--no-daemon"));
}

#[test]
fn update_help_and_disabled_json_work_cleanly() {
    let help = Command::new(bin())
        .args(["update", "--help"])
        .output()
        .expect("run update --help");
    assert!(help.status.success());
    let help_out = String::from_utf8_lossy(&help.stdout);
    assert!(help_out.contains("--check"));
    assert!(help_out.contains("--open"));

    let disabled = Command::new(bin())
        .env("FOLDBLOCK_NO_UPDATE_CHECK", "1")
        .args(["update", "--format", "json"])
        .output()
        .expect("run update disabled");
    assert!(disabled.status.success());
    let val: Value = serde_json::from_slice(&disabled.stdout).expect("valid JSON");
    assert_eq!(val["schema_version"], 1);
    assert_eq!(val["data"]["source"], "disabled");
    assert_eq!(val["data"]["update_available"], false);
}
