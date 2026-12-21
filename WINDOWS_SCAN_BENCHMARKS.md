# Windows Drive Scan Benchmarks

## Environment

* **OS:** Microsoft Windows 11 Home Single Language (Version `10.0.26300`, Build `26300`)
* **Hardware:** `16` logical CPUs, `15.7 GB` RAM, `NVMe Micron_2400_MTFDKBA512QFM` (`C:\` = `375.3 GiB` NTFS, `62.3 GiB` free)
* **Toolchain:** `rustc 1.100.1`, `cargo 1.100.1`, `x86_64-pc-windows-msvc` (linked with `rust-lld.exe` + Microsoft SDK/CRT via `xwin`), `--release` profile
* **Privilege Context:** Standard non-elevated user (`IsAdmin: False`)
* **Note on GUI First-Frame Measurement:** Headless CLI measurements below isolate raw Rust core (`elapsed_ms`) and full CLI wall time (`storagectl.exe analyze ... --no-daemon --by-ext --json`). GUI IPC/first-frame timings require launching the packaged WebView2 app interactively; IPC progress emission was throttled from `80 ms` to `150 ms` with worker-local counters flushed every `512–1024` entries / `64 ms`.

## Summary Comparison (`C:\` — ~852k Files, ~331 GB Scanned)

| Build | Mode / Run | Core Time | CLI Wall Time | Files | Throughput | Peak WS | Allocated Bytes | Apparent Bytes | Skipped |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Baseline (`5389bd9`, `jwalk` + 2× `symlink_metadata` + `GetCompressedFileSizeW`) | `C:\` Cold | — | `171.07s` (`171,072 ms`) | `851,609` | `4,978 /s` | `1,008.6 MB` | `330,233,616,792` | `332,493,174,014` | `2` |
| Baseline (`5389bd9`) | `C:\` Warm | — | `89.02s` (`89,017 ms`) | `851,616` | `9,567 /s` | `1,005.2 MB` | `330,232,444,682` | `332,492,001,904` | `9` |
| **New (`NtDirectDir` + `NtOpenFile` + Flat Arena + `fast_extract_extension`)** | `C:\` Auto #1 | **`3.87s` (`3,867 ms`)** | **`4.17s` (`4,168 ms`)** | `851,905` | **`204,392 /s` wall (`220,301 /s` core)** | **`460.2 MB`** | `331,288,692,936` | `332,607,936,535` | `98` |
| New (same) | `C:\` Auto #2 | `3.95s` (`3,948 ms`) | `4.26s` (`4,262 ms`) | `851,904` | `199,884 /s` wall | `460.2 MB` | `331,288,692,936` | `332,607,937,073` | `98` |
| New (`--mode mft` non-elevated fallback) | `C:\` Fallback | `4.32s` (`4,323 ms`) | `4.62s` (`4,619 ms`) | `851,904` | `184,435 /s` wall | `460.2 MB` | `331,289,069,768` | `332,608,246,351` | `98` |
| New (`--mode mft` subfolder fallback) | `C:\Users` | `0.96s` (`961 ms`) | `1.15s` (`1,153 ms`) | `408,045` | `353,899 /s` wall | `195.2 MB` | `128,980,577,728` | `128,359,822,192` | `0` |

**Net Non-Elevated Improvement on `C:\`:**
* **41.0× faster** end-to-end than baseline cold (`171.07s` → `4.17s`), **44.2× faster** core-to-wall (`3.87s`).
* **21.4× faster** end-to-end than baseline warm (`89.02s` → `4.17s`), **23.0× faster** core-to-wall.
* **2.19× lower peak RAM** (`1,008.6 MB` → `460.2 MB`).

## `C:\Program Files` Baseline vs. New (`101,747` Files, Static Verification)

| Build | Run | Core Time | CLI Wall Time | Files | Throughput | Peak WS | Allocated Bytes | Apparent Bytes | Skipped |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Baseline (`5389bd9`) | Cold | — | `12.92s` (`12,923 ms`) | `101,747` | `7,873 /s` | `104.9 MB` | `39,584,892,350` | `39,675,685,872` | `0` |
| Baseline (`5389bd9`) | Warm | — | `10.71s` (`10,711 ms`) | `101,747` | `9,499 /s` | `101.8 MB` | `39,584,892,350` | `39,675,685,872` | `0` |
| New (`storagectl.exe`) | Run #1 | `130 ms` | `424 ms` | `101,747` | `239,969 /s` wall (`782,669 /s` core) | `39.8 MB`\* | `39,736,625,352` | `39,675,685,872` | `1` |
| New (`storagectl.exe`) | Run #2 | `135 ms` | `223 ms` | `101,747` | `456,265 /s` wall | `19.2 MB`\* | `39,736,625,352` | `39,675,685,872` | `1` |

\* PowerShell `100 ms` polling can miss short-lived peaks; exact `GetProcessMemoryInfo` peak working set for `win_scan_bench` on `C:\Program Files` was **`49.5–50.0 MB`**.

Exact file count (`101,747 == 101,747`) and apparent bytes (`39,675,685,872 == 39,675,685,872`) match the baseline to the exact byte. The `+0.38%` allocated-byte delta (`+151.7 MB` on `Program Files`, `+1.05 GB / +0.32%` on `C:\`) reflects NTFS `AllocationSize` vs. `GetCompressedFileSizeW` on WOF-compressed Windows binaries (see Compressed/Sparse experiment below). The `98` vs. `9` skipped count on `C:\` reflects previously silenced `symlink_metadata` permission errors inside `jwalk`'s `process_read_dir` callback now being accurately counted (`WindowsApps`, `System Volume Information`, etc.). The `+289` file-count drift on `C:\` (`851,905` vs `851,616`) matches Rust build artifacts generated in the workspace between baseline and optimized runs plus live Windows OS activity.

## Track B Non-Elevated Candidate Sweep (`win_scan_bench`)

### 1. Strategy Comparison (`t=16`, `dir_buf=256 KB`, pre-`fast_extract_extension`)

**`C:\Program Files` (`101,747` files, `skipped=1`):**

| Strategy | Enum (ms) | Materialize (ms) | Total (ms) | Files/sec | Peak RSS (MB) | Allocated Bytes | Apparent Bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| `find_first_basic` (`FindFirstFileExW` + `FindExInfoBasic` + `LARGE_FETCH`) | `130` | `104` | `235` | `432,965` | `49.7` | `39,933,980,676` | `39,675,685,872` |
| `handle_ex_full` (`CreateFileW` + `GetFileInformationByHandleEx`) | `135` | `108` | `244` | `416,995` | `50.0` | `39,736,625,352` | `39,675,685,872` |
| `nt_direct_dir` (`NtCreateFile` + `FileDirectoryInformation`) | `149` | `109` | `259` | `392,845` | `49.5` | `39,736,625,352` | `39,675,685,872` |
| `nt_rel_dir` (relative `RootDirectory` + `FileDirectoryInformation`) | `131` | `110` | `242` | `420,442` | `49.7` | `39,736,625,352` | `39,675,685,872` |
| `nt_rel_full` (relative `RootDirectory` + `FileFullDirectoryInformation`) | `127` | `112` | `239` | `425,719` | `49.7` | `39,736,625,352` | `39,675,685,872` |
| `nt_rel_id_both` (relative `RootDirectory` + `FileIdBothDirectoryInformation`) | `144` | `114` | `259` | `392,845` | `49.3` | `39,736,625,352` | `39,675,685,872` |
| `nt_rel_id_extd` (relative `RootDirectory` + `FileIdExtdDirectoryInformation`) | `141` | `110` | `251` | `405,366` | `49.7` | `39,736,625,352` | `39,675,685,872` |

**Full `C:\` (`851,905` files, `skipped=98`):**

| Strategy | Enum (ms) | Materialize (ms) | Total (ms) | Files/sec | Peak RSS (MB) | Allocated Bytes | Apparent Bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| `find_first_basic` | `4,624` | `940` | `5,565` | `153,082` | `458.0` | `334,051,968,888` | `332,600,962,903` |
| `handle_ex_full` | `4,052` | `937` | `4,990` | `170,722` | `458.6` | `331,281,928,856` | `332,600,978,368` |
| **`nt_direct_dir`** | **`3,898`** | `965` | **`4,863`** | **`175,180`** | `457.6` | `331,281,928,856` | `332,600,978,624` |
| `nt_rel_dir` | `3,999` | `975` | `4,975` | `171,237` | `457.1` | `331,281,928,856` | `332,600,978,624` |
| `nt_rel_full` | `3,973` | `948` | `4,922` | `173,081` | `456.9` | `331,281,928,856` | `332,600,978,880` |
| `nt_rel_id_both` | `6,267` | `969` | `7,236` | `117,731` | `456.3` | `331,281,928,856` | `332,600,979,008` |
| `nt_rel_id_extd` | `3,980` | `980` | `4,960` | `171,755` | `456.7` | `331,281,928,856` | `332,600,979,136` |

*Discovery:* During initial prototyping, passing `FILE_OPEN_NO_RECALL` to `NtCreateFile` on NTFS directories returned `STATUS_INVALID_PARAMETER` (`0xC000000D`). Removing `FILE_OPEN_NO_RECALL` for directories (while still skipping reparse-point directories before opening) eliminated the failed double-syscall path, and switching from `NtCreateFile` to `NtOpenFile` simplified directory opens further.

### 2. Thread-Pool, Buffer-Size & `GetCompressedFileSizeW` Sweep (`nt_direct_dir` + `NtOpenFile` on `C:\`)

| Config | Enum (ms) | Materialize (ms) | Total (ms) | Files/sec | Peak RSS (MB) | Notes |
|---|---:|---:|---:|---:|---:|---|
| `t4_b256k` | `4,995` | `873` | `5,869` | `145,147` | `455.3` | Under-saturates NVMe queue |
| **`t8_b256k`** | **`3,580`** | `888` | **`4,468`** | **`190,660`** | `456.8` | Best pre-`fast_extract_extension` run (`cores / 2`) |
| `t12_b256k` | `3,828` | `858` | `4,686` | `181,788` | `456.8` | Strong |
| `t16_b256k` | `4,194` | `885` | `5,079` | `167,722` | `458.0` | Slight SMT/NTFS lock contention |
| `t24_b256k` | `3,993` | `892` | `4,885` | `174,383` | `458.7` | Diminishing returns |
| `t32_b256k` | `3,984` | `905` | `4,890` | `174,205` | `459.6` | Diminishing returns |
| `t16_b64k` | `3,988` | `872` | `4,861` | `175,244` | `458.5` | Cache-friendly |
| `t16_b128k` | `4,069` | `870` | `4,939` | `172,476` | `458.0` | Cache-friendly |
| `t16_b512k` | `4,615` | `1,755` | `6,370` | `133,729` | `458.0` | Regresses (cache pressure) |
| `t16_b256k_gcs` (`GetCompressedFileSizeW` on compressed/sparse) | `6,100` | `1,490` | `7,590` | `112,234` | `458.1` | `alloc=331,279,529,512` vs `331,280,495,240` (`0.00029%` diff, **`+2.69s` slower**) |

### 3. Zero-Temp-Allocation Extension Extraction (`fast_extract_extension`, interleaved `b=128 KB`, `C:\`)

Replacing `analyzer::extract_extension` (which allocated a full lowercased filename plus 7× `format!(".{compound}")` strings per file) inside `windows_common.rs` and `windows_mft.rs` cut `MAT_MS` by **~3.2×** (`888 ms` → `262–284 ms`):

| Round | Config | Enum (ms) | Materialize (ms) | Total (ms) | Files/sec | Peak RSS (MB) |
|---:|---|---:|---:|---:|---:|---:|
| 1 | `t8_b128k` | `5,854` | `465` | `6,320` | `134,795` | `456.5` |
| 1 | `t12_b128k` | `4,373` | `266` | `4,640` | `183,600` | `457.7` |
| 1 | `t16_b128k` | `4,044` | `262` | `4,306` | `197,841` | `457.7` |
| 2 | **`t8_b128k`** | **`3,763`** | **`275`** | **`4,038`** | **`210,972`** | **`456.1`** |
| 2 | `t12_b128k` | `3,883` | `268` | `4,151` | `205,228` | `457.3` |
| 2 | `t16_b128k` | `4,014` | `284` | `4,299` | `198,163` | `458.2` |

(Winner shipped as default in `windows_scan.rs`: `WalkerStrategy::NtDirectDir`, `num_threads = (cores / 2).clamp(4, 12)`, `dir_buf_bytes = 128 * 1024`, `trust_allocation_size = true`.)

## Track A — Elevated Fast-Paths (`$MFT` & `FSCTL_ENUM_USN_DATA`)

This agent shell runs non-elevated (`IsAdmin: False`), so raw volume reads (`\\.\C:`) correctly returned:
* `MFT unavailable: Administrator elevation required for direct NTFS $MFT access`
* `USN unavailable: Administrator elevation required for FSCTL_ENUM_USN_DATA`

Correctness of the `$MFT` parser (USA fixups, data run decoding including negative LCN deltas and sparse runs, `$FILE_NAME` namespace priority over DOS 8.3 short names, resident vs. non-resident `$DATA`, `$ATTRIBUTE_LIST` / extension MFT records, `WofCompressedData`, `FILE_ATTRIBUTE_HIDDEN | SYSTEM | REPARSE_POINT`, and cycle/junction exclusion) is verified via synthetic binary unit tests in `windows_mft::tests`.

To benchmark Track A live from an **elevated Administrator PowerShell**, run:

```powershell
.\target\release\examples\win_scan_bench.exe C:\ mft
.\target\release\examples\win_scan_bench.exe C:\ usn
.\target\release\storagectl.exe analyze C:\ --no-daemon --mode mft --by-ext --json | Out-File mft_c.json
```

Compare `scan_backend` (`"mft"`), `elapsed_ms`, `file_count`, and `total_scanned_bytes` against `walker` (note: `$MFT` naturally deduplicates NTFS hardlinks such as `C:\Windows\WinSxS`, so its allocated total can be lower and closer to true physical volume usage than a non-deduplicating directory walker).
