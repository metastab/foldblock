use std::collections::HashMap;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, Mutex};

const KNOWN_AGENT_BIN_NAMES: &[&str] = &[
    "polkit-kde-authentication-agent-1",
    "hyprpolkitagent",
    "polkit-gnome-authentication-agent-1",
    "polkit-mate-authentication-agent-1",
    "lxqt-policykit-agent",
    "xfce-polkit",
    "pantheon-agent-polkit",
    "soteria",
    "gnome-shell",
];

const KNOWN_SYSTEMD_USER_UNITS: &[&str] =
    &["hyprpolkitagent.service", "plasma-polkit-agent.service"];

const KNOWN_AGENT_PATHS: &[&str] = &[
    "/usr/lib/hyprpolkitagent",
    "/usr/libexec/hyprpolkitagent",
    "/usr/lib/polkit-kde-authentication-agent-1",
    "/usr/libexec/polkit-kde-authentication-agent-1",
    "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1",
    "/usr/libexec/polkit-gnome-authentication-agent-1",
    "/usr/lib/mate-polkit/polkit-mate-authentication-agent-1",
    "/usr/libexec/polkit-mate-authentication-agent-1",
    "/usr/lib/lxqt-policykit-agent",
    "/usr/lib/xfce-polkit/xfce-polkit",
    "/usr/lib/soteria-polkit/soteria",
];

#[derive(Debug, Clone, Serialize)]
pub struct PolkitAuthPromptEvent {
    pub request_id: u64,
    pub title: String,
    pub message: String,
    pub prompt: String,
}

#[derive(Default)]
pub struct PolkitAuthBroker {
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Option<String>>>>,
}

impl PolkitAuthBroker {
    pub async fn request_password(
        self: &Arc<Self>,
        app: &AppHandle,
        title: String,
        message: String,
        prompt: String,
    ) -> Option<String> {
        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(request_id, tx);

        let _ = app.emit(
            "polkit-auth-prompt",
            PolkitAuthPromptEvent {
                request_id,
                title,
                message,
                prompt,
            },
        );

        let res = rx.await.ok().flatten();
        let _ = app.emit("polkit-auth-closed", request_id);
        res
    }

    pub async fn submit(&self, request_id: u64, password: Option<String>) -> bool {
        if let Some(tx) = self.pending.lock().await.remove(&request_id) {
            let _ = tx.send(password);
            true
        } else {
            false
        }
    }
}

/// Returns true if a Polkit authentication agent process is currently running for our UID.
pub fn is_external_polkit_agent_running() -> bool {
    let uid = unsafe { libc::geteuid() };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };

    for ent in entries.flatten() {
        let name = ent.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let proc_dir = ent.path();
        let Ok(meta) = std::fs::metadata(&proc_dir) else {
            continue;
        };
        if meta.uid() != uid {
            continue;
        }

        if let Ok(comm) = std::fs::read_to_string(proc_dir.join("comm")) {
            let comm_trim = comm.trim();
            if KNOWN_AGENT_BIN_NAMES.contains(&comm_trim) {
                return true;
            }
        }
        if let Ok(cmdline) = std::fs::read(proc_dir.join("cmdline")) {
            if let Some(arg0_bytes) = cmdline.split(|&b| b == 0).next() {
                if let Ok(arg0) = std::str::from_utf8(arg0_bytes) {
                    if let Some(bin_name) = Path::new(arg0).file_name().and_then(|s| s.to_str()) {
                        if KNOWN_AGENT_BIN_NAMES.contains(&bin_name) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn inapp_polkit_forced() -> bool {
    std::env::var_os("FOLDBLOCK_INAPP_AUTH")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Returns true if an external desktop Polkit agent is currently registered and active
/// for this session (unless `FOLDBLOCK_INAPP_AUTH=1` explicitly prefers in-app prompting).
pub fn use_external_polkit_agent() -> bool {
    if inapp_polkit_forced() {
        return false;
    }
    is_external_polkit_agent_running()
}

/// Attempts to start an installed desktop Polkit agent in the current graphical session
/// if none is active yet. Used only as a last-resort fallback if `pkttyagent` is unavailable.
pub async fn ensure_desktop_polkit_agent() -> bool {
    if is_external_polkit_agent_running() {
        return true;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none() {
        return false;
    }

    tokio::task::spawn_blocking(|| {
        if is_external_polkit_agent_running() {
            return true;
        }

        for unit in KNOWN_SYSTEMD_USER_UNITS {
            if let Ok(st) = StdCommand::new("systemctl")
                .args(["--user", "start", unit])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if st.success() && wait_for_agent_ready(Duration::from_millis(700)) {
                    return true;
                }
            }
        }

        for candidate in KNOWN_AGENT_PATHS {
            let path = Path::new(candidate);
            if !path.is_file() {
                continue;
            }
            if StdCommand::new(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .is_ok()
                && wait_for_agent_ready(Duration::from_millis(700))
            {
                return true;
            }
        }

        is_external_polkit_agent_running()
    })
    .await
    .unwrap_or(false)
}

fn wait_for_agent_ready(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if is_external_polkit_agent_running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    is_external_polkit_agent_running()
}

fn read_proc_starttime(pid: u32) -> Option<u64> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = raw.rsplit_once(')')?.1;
    after_comm.split_whitespace().nth(19)?.parse().ok()
}

fn open_pty_pair() -> Result<(OwnedFd, OwnedFd), String> {
    let mut master_raw: libc::c_int = -1;
    let mut slave_raw: libc::c_int = -1;
    // SAFETY: valid pointers for master/slave fds; optional termp/winp are null.
    let rc = unsafe {
        libc::openpty(
            &mut master_raw,
            &mut slave_raw,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "Failed to allocate PTY for Polkit agent: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: openpty returned 0 with valid owned file descriptors.
    let master = unsafe { OwnedFd::from_raw_fd(master_raw) };
    // SAFETY: openpty returned 0 with valid owned file descriptors.
    let slave = unsafe { OwnedFd::from_raw_fd(slave_raw) };

    // Set CLOEXEC on master so spawned children don't hold extra master references.
    // SAFETY: master is a valid open fd.
    unsafe {
        libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
    }

    // Disable local echo on the slave terminal so password bytes do not echo back.
    // SAFETY: slave is a valid PTY fd.
    unsafe {
        let mut tio: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(slave.as_raw_fd(), &mut tio) == 0 {
            tio.c_lflag &= !libc::ECHO;
            let _ = libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &tio);
        }
    }

    Ok((master, slave))
}

fn open_pipe_fds() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds: [libc::c_int; 2] = [-1, -1];
    // SAFETY: fds points to a 2-element array of c_int.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(format!(
            "Failed to create notification pipe: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: pipe2 returned 0 with two valid fds.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PtyPromptKind {
    IdentitySelect { choice: String },
    Password { message: String, prompt: String },
}

fn strip_ansi_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
            continue;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn detect_pty_prompt(tail: &str) -> Option<PtyPromptKind> {
    let normalized = strip_ansi_escapes(tail);
    let trimmed = normalized.trim_end();
    if trimmed.is_empty() {
        return None;
    }

    let last_line = trimmed.lines().last().unwrap_or("").trim();
    let lower_last = last_line.to_ascii_lowercase();

    if lower_last.contains("choose identity") && last_line.ends_with(':') {
        let current_user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_default();
        let mut chosen = "1".to_string();
        for line in trimmed.lines() {
            let l = line.trim();
            if let Some((num, rest)) = l.split_once('.') {
                if num.trim().bytes().all(|b| b.is_ascii_digit())
                    && !current_user.is_empty()
                    && rest
                        .split_whitespace()
                        .next()
                        .is_some_and(|u| u == current_user)
                {
                    chosen = num.trim().to_string();
                    break;
                }
            }
        }
        return Some(PtyPromptKind::IdentitySelect { choice: chosen });
    }

    if lower_last.ends_with("password:")
        || lower_last.ends_with("passphrase:")
        || lower_last.ends_with("pin:")
        || (lower_last.contains("password") && last_line.ends_with(':'))
    {
        let context: Vec<&str> = trimmed
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != last_line && !l.starts_with("===="))
            .collect();
        let message = if context.is_empty() {
            "Administrator privileges are required to perform this operation.".to_string()
        } else {
            context.join("\n")
        };
        return Some(PtyPromptKind::Password {
            message,
            prompt: last_line.trim_end_matches(':').trim().to_string(),
        });
    }

    None
}

fn spawn_pty_prompt_driver(
    master_fd: OwnedFd,
    cancel_r: OwnedFd,
    app: AppHandle,
    broker: Arc<PolkitAuthBroker>,
    runtime_handle: tokio::runtime::Handle,
    user_cancelled: Arc<AtomicBool>,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut raw_output = Vec::<u8>::new();
        let mut tail_raw = Vec::<u8>::new();
        let mut chunk = [0u8; 4096];

        loop {
            let mut pfds = [
                libc::pollfd {
                    fd: master_fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: cancel_r.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];

            let timeout_ms = if tail_raw.is_empty() { -1 } else { 70 };
            // SAFETY: pfds points to 2 valid pollfd entries.
            let nready = unsafe { libc::poll(pfds.as_mut_ptr(), 2, timeout_ms) };
            if nready < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }

            if (pfds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
                break;
            }

            if (pfds[0].revents & libc::POLLIN) != 0 {
                // SAFETY: master_fd is valid and chunk is writable.
                let n = unsafe {
                    libc::read(
                        master_fd.as_raw_fd(),
                        chunk.as_mut_ptr().cast::<libc::c_void>(),
                        chunk.len(),
                    )
                };
                if n > 0 {
                    let slice = &chunk[..n as usize];
                    raw_output.extend_from_slice(slice);
                    tail_raw.extend_from_slice(slice);
                    continue;
                } else if n == 0 {
                    break;
                } else {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    break;
                }
            }

            if (pfds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                break;
            }

            // Timeout reached while tail_raw is non-empty -> check if waiting at a prompt
            if nready == 0 && !tail_raw.is_empty() {
                let tail_str = String::from_utf8_lossy(&tail_raw);
                if let Some(kind) = detect_pty_prompt(&tail_str) {
                    match kind {
                        PtyPromptKind::IdentitySelect { choice } => {
                            let line = format!("{choice}\n");
                            write_all_fd(master_fd.as_raw_fd(), line.as_bytes());
                            tail_raw.clear();
                        }
                        PtyPromptKind::Password { message, prompt } => {
                            let answer = runtime_handle.block_on(broker.request_password(
                                &app,
                                "Administrator Authentication".to_string(),
                                message,
                                prompt,
                            ));
                            tail_raw.clear();
                            match answer {
                                Some(mut pw) => {
                                    let mut payload = Vec::with_capacity(pw.len() + 1);
                                    payload.extend_from_slice(pw.as_bytes());
                                    payload.push(b'\n');
                                    write_all_fd(master_fd.as_raw_fd(), &payload);
                                    // Clear sensitive buffers promptly after write.
                                    payload.fill(0);
                                    // SAFETY: replacing with zero bytes leaves valid UTF-8 '\0' bytes.
                                    unsafe { pw.as_bytes_mut().fill(0) };
                                }
                                None => {
                                    user_cancelled.store(true, Ordering::Relaxed);
                                    write_all_fd(master_fd.as_raw_fd(), b"\x03");
                                    break;
                                }
                            }
                        }
                    }
                } else if tail_raw.len() > 8192 {
                    let keep_from = tail_raw.len().saturating_sub(2048);
                    tail_raw.drain(..keep_from);
                }
            }
        }

        let _ = app.emit("polkit-auth-closed", 0u64);
        String::from_utf8_lossy(&raw_output)
            .replace('\r', "")
            .trim()
            .to_string()
    })
}

fn write_all_fd(fd: libc::c_int, mut buf: &[u8]) {
    while !buf.is_empty() {
        // SAFETY: fd is valid open PTY master fd and buf points to readable bytes.
        let n = unsafe { libc::write(fd, buf.as_ptr().cast::<libc::c_void>(), buf.len()) };
        if n <= 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        buf = &buf[n as usize..];
    }
}

fn build_pkttyagent_args(proc_arg: &str, notify_arg: &str, force_inapp: bool) -> Vec<String> {
    let mut args = vec!["--process".to_string(), proc_arg.to_string()];
    // Only use --fallback when no forced override is requested; otherwise polkitd
    // defers to any active session agent (such as plasma-polkit-agent).
    if !force_inapp {
        args.push("--fallback".to_string());
    }
    args.push("--notify-fd".to_string());
    args.push(notify_arg.to_string());
    args
}

/// Active `pkttyagent` registration guard bound to this process for D-Bus and
/// `pkexec --disable-internal-agent` calls when no external GUI Polkit agent is used.
pub struct PkttyAgentGuard {
    child: Option<std::process::Child>,
    cancel_w: Option<OwnedFd>,
    driver: Option<std::thread::JoinHandle<String>>,
    user_cancelled: Arc<AtomicBool>,
}

impl PkttyAgentGuard {
    pub fn was_cancelled(&self) -> bool {
        self.user_cancelled.load(Ordering::Relaxed)
    }

    pub fn start(app: &AppHandle, broker: Arc<PolkitAuthBroker>) -> Result<Self, String> {
        let pkttyagent = Path::new("/usr/bin/pkttyagent");
        if !pkttyagent.is_file() {
            return Err("No Polkit authentication agent is running and `/usr/bin/pkttyagent` was not found.".to_string());
        }

        let pid = std::process::id();
        let proc_arg = if let Some(start) = read_proc_starttime(pid) {
            format!("{pid},{start}")
        } else {
            pid.to_string()
        };

        let (master_fd, slave_fd) = open_pty_pair()?;
        let (notify_r, notify_w) = open_pipe_fds()?;
        let (cancel_r, cancel_w) = open_pipe_fds()?;

        let slave_raw = slave_fd.as_raw_fd();
        let notify_w_raw = notify_w.as_raw_fd();
        let notify_arg = notify_w_raw.to_string();

        let slave_stdin = File::from(slave_fd.try_clone().map_err(|e| e.to_string())?);
        let slave_stdout = File::from(slave_fd.try_clone().map_err(|e| e.to_string())?);
        let slave_stderr = File::from(slave_fd);

        let args = build_pkttyagent_args(&proc_arg, &notify_arg, inapp_polkit_forced());
        let mut cmd = StdCommand::new(pkttyagent);
        cmd.args(&args)
            .stdin(Stdio::from(slave_stdin))
            .stdout(Stdio::from(slave_stdout))
            .stderr(Stdio::from(slave_stderr));

        // SAFETY: only async-signal-safe syscalls (setsid, ioctl TIOCSCTTY, fcntl) run post-fork.
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(slave_raw, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::fcntl(notify_w_raw, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start fallback pkttyagent: {e}"))?;

        drop(notify_w);

        // Wait until pkttyagent closes notify_w once registered with polkitd.
        let mut pfd = libc::pollfd {
            fd: notify_r.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pfd points to a valid pollfd referencing notify_r.
        let _ = unsafe { libc::poll(&mut pfd, 1, 2000) };
        drop(notify_r);

        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "Fallback pkttyagent exited early with status {status}"
            ));
        }

        let user_cancelled = Arc::new(AtomicBool::new(false));
        let driver = spawn_pty_prompt_driver(
            master_fd,
            cancel_r,
            app.clone(),
            broker,
            tokio::runtime::Handle::current(),
            user_cancelled.clone(),
        );

        Ok(Self {
            child: Some(child),
            cancel_w: Some(cancel_w),
            driver: Some(driver),
            user_cancelled,
        })
    }
}

impl Drop for PkttyAgentGuard {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel_w.take() {
            let _ =
                unsafe { libc::write(cancel.as_raw_fd(), b"x".as_ptr().cast::<libc::c_void>(), 1) };
            drop(cancel);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.driver.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_starttime_parses_for_self() {
        assert!(read_proc_starttime(std::process::id()).is_some());
    }

    #[test]
    fn detects_password_and_identity_prompts() {
        let banner = "\
==== AUTHENTICATING FOR org.freedesktop.policykit.exec ====\n\
Authentication is needed to run `/usr/bin/pacman' as the super user\n\
Authenticating as: alice\n\
Password: ";
        assert_eq!(
            detect_pty_prompt(banner),
            Some(PtyPromptKind::Password {
                message: "Authentication is needed to run `/usr/bin/pacman' as the super user\nAuthenticating as: alice".to_string(),
                prompt: "Password".to_string(),
            })
        );

        let non_prompt = "Authenticating as: alice";
        assert_eq!(detect_pty_prompt(non_prompt), None);
    }

    #[test]
    fn pkttyagent_args_respect_force_inapp() {
        assert_eq!(
            build_pkttyagent_args("123,456", "7", false),
            vec!["--process", "123,456", "--fallback", "--notify-fd", "7"]
        );
        assert_eq!(
            build_pkttyagent_args("123,456", "7", true),
            vec!["--process", "123,456", "--notify-fd", "7"]
        );
    }
}
