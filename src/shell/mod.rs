pub mod vt;

use std::{
    io::{Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::broadcast;

use self::vt::Term;

pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

#[derive(Clone, Debug)]
pub enum ShellEvent {
    Data(Bytes),
    Exited(i64),
}

struct ShellOutput {
    term: Term,
    exit_code: Option<i64>,
}

pub struct Shell {
    pid: Option<u32>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    output: Mutex<ShellOutput>,
    tx: broadcast::Sender<ShellEvent>,
}

impl Shell {
    pub fn spawn(cwd: &Path, scrollback_lines: usize) -> anyhow::Result<Arc<Shell>> {
        let pair = native_pty_system().openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let shell_bin = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut cmd = CommandBuilder::new(&shell_bin);
        cmd.args(["-lc", "exec bash"]);
        cmd.cwd(cwd);
        cmd.env_remove("LEMON_TOKEN");
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let shell = Arc::new(Shell {
            pid: child.process_id(),
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            output: Mutex::new(ShellOutput {
                term: Term::new(80, 24, scrollback_lines),
                exit_code: None,
            }),
            tx: broadcast::channel(1024).0,
        });

        let sh = shell.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut out = sh.output.lock().unwrap();
                        out.term.process(&buf[..n]);
                        let _ = sh.tx.send(ShellEvent::Data(Bytes::copy_from_slice(&buf[..n])));
                    }
                }
            }
            let code = child.wait().map(|st| st.exit_code() as i64).unwrap_or(-1);
            let mut out = sh.output.lock().unwrap();
            out.exit_code = Some(code);
            let _ = sh.tx.send(ShellEvent::Exited(code));
        });

        Ok(shell)
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn running(&self) -> bool {
        self.output.lock().unwrap().exit_code.is_none()
    }

    pub fn write(&self, data: &[u8]) -> std::io::Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(data)?;
        w.flush()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> anyhow::Result<()> {
        let mut out = self.output.lock().unwrap();
        self.master.lock().unwrap().resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        out.term.resize(cols, rows);
        Ok(())
    }

    pub fn attach(&self) -> (Bytes, Option<i64>, broadcast::Receiver<ShellEvent>) {
        let out = self.output.lock().unwrap();
        (Bytes::from(out.term.snapshot()), out.exit_code, self.tx.subscribe())
    }

    pub async fn terminate(&self, grace: Duration) {
        if !self.running() {
            return;
        }
        self.signal(libc::SIGHUP);
        if !self.wait_exit(grace).await {
            tracing::warn!(pid = ?self.pid, "shell ignored SIGHUP, sending SIGKILL");
            self.signal(libc::SIGKILL);
            self.wait_exit(Duration::from_secs(1)).await;
        }
    }

    fn signal(&self, sig: libc::c_int) {
        if let Some(pid) = self.pid
            && self.running()
        {
            signal_tree(pid as libc::pid_t, sig);
        }
    }

    async fn wait_exit(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while self.running() {
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }
}

fn signal_tree(pid: libc::pid_t, sig: libc::c_int) {
    unsafe {
        libc::kill(-pid, sig);
        libc::kill(pid, sig);
    }
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for e in entries.flatten() {
            let Some(p) = e.file_name().to_str().and_then(|s| s.parse::<libc::pid_t>().ok()) else {
                continue;
            };
            unsafe {
                if p != pid && libc::getsid(p) == pid {
                    libc::kill(p, sig);
                }
            }
        }
    }
}
