//! Phase-local CPU accounting; whole-process lifetime is a separate instrument.
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
#[derive(Clone, Copy)]
pub struct Cpu {
    kernel: u64,
    user: u64,
}
impl Cpu {
    pub fn delta(self, later: Self) -> Value {
        json!({"kernel_ns":later.kernel.saturating_sub(self.kernel),"user_ns":later.user.saturating_sub(self.user)})
    }
}
pub fn epoch_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        .min(u64::MAX as u128) as u64
}
#[cfg(windows)]
mod native {
    use super::*;
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn ns(&self) -> u64 {
            (((self.high as u64) << 32) | self.low as u64).saturating_mul(100)
        }
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn GetProcessTimes(
            handle: *mut c_void,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetThreadTimes(
            handle: *mut c_void,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    pub fn sample(thread: bool) -> Option<Cpu> {
        let (mut created, mut exited, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        let ok = unsafe {
            if thread {
                GetThreadTimes(
                    GetCurrentThread(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            } else {
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            }
        };
        (ok != 0).then(|| Cpu {
            kernel: kernel.ns(),
            user: user.ns(),
        })
    }
}
pub fn cpu(thread: bool) -> Option<Cpu> {
    #[cfg(windows)]
    {
        native::sample(thread)
    }
    #[cfg(not(windows))]
    {
        let _ = thread;
        None
    }
}
pub struct Phase {
    start: u64,
    cpu: Option<Cpu>,
}
impl Phase {
    pub fn start() -> Self {
        let start = epoch_ns();
        eprintln!("{}", json!({"probe_phase":"start","epoch_ns":start}));
        Self {
            start,
            cpu: cpu(false),
        }
    }
    pub fn finish(self, result: &mut Value) {
        let end = epoch_ns();
        let measured = self
            .cpu
            .zip(cpu(false))
            .map(|(before, after)| before.delta(after));
        eprintln!("{}", json!({"probe_phase":"end","epoch_ns":end}));
        result["phase_start_epoch_ns"] = json!(self.start);
        result["phase_end_epoch_ns"] = json!(end);
        result["phase_cpu"] = json!(measured);
    }
}
