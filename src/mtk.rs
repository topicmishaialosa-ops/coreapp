use std::env;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct Backend {
    pub program: String,
    pub prefix: Vec<String>,
    pub label: String,
}

impl Backend {
    pub fn timeout(&self) -> Duration {
        let secs = env::var("MTK_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(25);
        Duration::from_secs(secs.max(1))
    }

    pub fn run(&self, args: &[String]) -> Result<String, String> {
        self.run_with_timeout(args, self.timeout())
    }

    pub fn run_with_timeout(&self, args: &[String], timeout: Duration) -> Result<String, String> {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = env::temp_dir().join(format!("coreapp-{}-{}", std::process::id(), id));
        let out_path = base.with_extension("out");
        let err_path = base.with_extension("err");

        let out_file = File::create(&out_path).map_err(|e| format!("temp out: {e}"))?;
        let err_file = File::create(&err_path).map_err(|e| format!("temp err: {e}"))?;

        let mut child = Command::new(&self.program)
            .args(&self.prefix)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file))
            .spawn()
            .map_err(|e| format!("не удалось запустить {}: {e}", self.program))?;

        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = fs::remove_file(&out_path);
                        let _ = fs::remove_file(&err_path);
                        return Err(format!(
                            "таймаут {} с (устройство не отвечает?)",
                            timeout.as_secs()
                        ));
                    }
                    thread::sleep(Duration::from_millis(80));
                }
                Err(e) => {
                    let _ = fs::remove_file(&out_path);
                    let _ = fs::remove_file(&err_path);
                    return Err(e.to_string());
                }
            }
        }

        let mut text = fs::read_to_string(&out_path).unwrap_or_default();
        let err = fs::read_to_string(&err_path).unwrap_or_default();
        let _ = fs::remove_file(&out_path);
        let _ = fs::remove_file(&err_path);

        if !err.trim().is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&err);
        }
        Ok(text)
    }
}

pub fn detect() -> Option<Backend> {
    if let Ok(custom) = env::var("MTKCLIENT_CMD") {
        let parts: Vec<String> = custom.split_whitespace().map(|s| s.to_string()).collect();
        if let Some((program, prefix)) = parts.split_first() {
            return Some(Backend {
                program: program.clone(),
                prefix: prefix.to_vec(),
                label: custom,
            });
        }
    }

    if let Some(path) = which("mtk") {
        return Some(Backend {
            program: path,
            prefix: Vec::new(),
            label: "mtkclient (mtk CLI)".to_string(),
        });
    }

    if python_has_mtkclient() {
        return Some(Backend {
            program: "python3".to_string(),
            prefix: vec!["-m".to_string(), "mtkclient.mtk".to_string()],
            label: "mtkclient (python3 -m mtkclient.mtk)".to_string(),
        });
    }

    None
}

fn which(name: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate: PathBuf = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn python_has_mtkclient() -> bool {
    Command::new("python3")
        .args(["-c", "import mtkclient"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
