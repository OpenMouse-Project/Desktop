//! Windows wakes sleeping threads on a tick of about 15.6 ms, so a 4 ms wait
//! lasts 15 and anything that reads a device in a loop lags well behind. While a
//! [`FineTimer`] is held the tick is 1 ms. It costs a little power, so hold one
//! only while something live is on screen. Elsewhere it does nothing.

pub struct FineTimer(());

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(milliseconds: u32) -> u32;
    fn timeEndPeriod(milliseconds: u32) -> u32;
}

impl FineTimer {
    pub fn start() -> Self {
        // SAFETY: takes a number; every call is matched by the one in `drop`.
        #[cfg(windows)]
        unsafe {
            timeBeginPeriod(1);
        }
        Self(())
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        // SAFETY: undoes the request made in `start`.
        #[cfg(windows)]
        unsafe {
            timeEndPeriod(1);
        }
    }
}
