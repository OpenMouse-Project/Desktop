//! Linux Suspend/Resume detector (S-Class §4.1): watches for
//! `PrepareForSleep` D-Bus signals from systemd-logind or sudden monotonic/wall
//! clock jumps indicative of system sleep/resume or VM pauses. Safe std-only
//! subprocess and thread plumbing — no unsafe code.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Time jump threshold indicating system resume from sleep/hibernate or VM pause.
pub const RESUME_CLOCK_JUMP: Duration = Duration::from_secs(15);

/// Cooldown window after a resume signal to prevent duplicate triggers.
pub const RESUME_COOLDOWN: Duration = Duration::from_secs(5);

/// Parser for `dbus-monitor` output tracking `PrepareForSleep`.
#[derive(Debug, Default, Clone, Copy)]
pub struct PrepareForSleepParser {
    saw_signal: bool,
}

impl PrepareForSleepParser {
    pub fn new() -> Self {
        Self { saw_signal: false }
    }

    /// Feed a line of dbus-monitor output. Returns true when a resume (PrepareForSleep false) is detected.
    pub fn feed_line(&mut self, line: &str) -> bool {
        let trimmed = line.trim();
        if trimmed.contains("PrepareForSleep") {
            self.saw_signal = true;
            return false;
        }
        if self.saw_signal {
            if trimmed == "boolean false" {
                self.saw_signal = false;
                return true;
            } else if trimmed == "boolean true" || trimmed.starts_with("signal ") || trimmed.starts_with("method ") {
                self.saw_signal = false;
                return false;
            }
        }
        false
    }
}

/// Detects clock jumps indicating sleep/resume or VM pause.
pub fn detect_clock_jump(wall_delta: Duration, mono_delta: Duration) -> bool {
    wall_delta > mono_delta + RESUME_CLOCK_JUMP || mono_delta > Duration::from_secs(2) + RESUME_CLOCK_JUMP
}

/// RAII handle owning the suspend/resume watcher background threads and d-bus monitor child process.
pub struct SuspendWatcherHandle {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    threads: Vec<JoinHandle<()>>,
}

impl SuspendWatcherHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

impl Drop for SuspendWatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawn the suspend and resume watcher.
pub fn spawn_suspend_watcher<F>(on_resume: F) -> SuspendWatcherHandle
where
    F: Fn() + Send + Sync + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(None));
    let mut threads = Vec::new();

    let last_resume = Arc::new(Mutex::new(None::<Instant>));
    let on_resume = Arc::new(on_resume);

    let notify_resume = {
        let last_resume = Arc::clone(&last_resume);
        let on_resume = Arc::clone(&on_resume);
        move || {
            let mut guard = match last_resume.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let now = Instant::now();
            if let Some(last) = *guard {
                if now.duration_since(last) < RESUME_COOLDOWN {
                    return;
                }
            }
            *guard = Some(now);
            drop(guard);
            on_resume();
        }
    };

    #[cfg(target_os = "linux")]
    {
        let dbus_cmd = Command::new("dbus-monitor")
            .args(["--system", "type='signal',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn();

        if let Ok(mut spawned) = dbus_cmd {
            if let Some(stdout) = spawned.stdout.take() {
                if let Ok(mut guard) = child.lock() {
                    *guard = Some(spawned);
                }
                let stop_reader = Arc::clone(&stop);
                let notify = notify_resume.clone();
                if let Ok(h) = std::thread::Builder::new()
                    .name("suspend-dbus-reader".into())
                    .spawn(move || {
                        let reader = BufReader::new(stdout);
                        let mut parser = PrepareForSleepParser::new();
                        for line in reader.lines() {
                            if stop_reader.load(Ordering::SeqCst) {
                                break;
                            }
                            match line {
                                Ok(l) => {
                                    if parser.feed_line(&l) {
                                        notify();
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    })
                {
                    threads.push(h);
                }
            }
        }
    }

    // Lightweight fallback clock-jump detector thread
    let stop_clock = Arc::clone(&stop);
    let notify_clock = notify_resume;
    if let Ok(h) = std::thread::Builder::new()
        .name("suspend-clock-jump".into())
        .spawn(move || {
            let mut last_wall = std::time::SystemTime::now();
            let mut last_mono = Instant::now();

            while !stop_clock.load(Ordering::SeqCst) {
                // Sleep in short 200ms slices so Drop returns promptly (~200ms max)
                let mut elapsed_slice = Duration::ZERO;
                while elapsed_slice < Duration::from_secs(2) {
                    if stop_clock.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                    elapsed_slice += Duration::from_millis(200);
                }

                let now_wall = std::time::SystemTime::now();
                let now_mono = Instant::now();

                let wall_delta = now_wall.duration_since(last_wall).unwrap_or_default();
                let mono_delta = now_mono.duration_since(last_mono);

                if detect_clock_jump(wall_delta, mono_delta) {
                    notify_clock();
                }

                last_wall = now_wall;
                last_mono = now_mono;
            }
        })
    {
        threads.push(h);
    }

    SuspendWatcherHandle {
        stop,
        child,
        threads,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_for_sleep_parser_detects_resume_only() {
        let mut p = PrepareForSleepParser::new();
        assert!(!p.feed_line("signal time=123.456 sender=:1.1 -> destination=(null destination) serial=45 path=/org/freedesktop/login1; interface=org.freedesktop.login1.Manager; member=PrepareForSleep"));
        assert!(!p.feed_line("   boolean true")); // entering sleep
        assert!(!p.feed_line("some random line"));

        assert!(!p.feed_line("member=PrepareForSleep"));
        assert!(p.feed_line("   boolean false")); // resume!
        assert!(!p.feed_line("   boolean false")); // shouldn't fire again without signal
    }

    #[test]
    fn clock_jump_detection_thresholds() {
        // Normal tick
        assert!(!detect_clock_jump(Duration::from_secs(2), Duration::from_secs(2)));
        // Wall jump ahead
        assert!(detect_clock_jump(Duration::from_secs(30), Duration::from_secs(2)));
        // Monotonic jump / VM pause
        assert!(detect_clock_jump(Duration::from_secs(2), Duration::from_secs(20)));
    }

    #[test]
    fn suspend_watcher_handle_drops_promptly() {
        let t0 = Instant::now();
        let h = spawn_suspend_watcher(|| {});
        drop(h);
        assert!(t0.elapsed() < Duration::from_secs(1));
    }
}
