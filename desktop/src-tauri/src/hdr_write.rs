//! Ordering of one confirmed Windows HDR write. Separated from Win32 calls
//! so power-transition races can be tested without a display.
const STALE: &str = "系统电源状态已变化，未切换 HDR。请刷新列表。";
const UNCERTAIN: &str = "已发送 HDR 请求，但无法确认结果。请检查 Windows 显示设置，不会自动重试。";

pub fn once<T>(
    current: impl Fn() -> bool,
    preflight: impl FnOnce() -> Result<T, String>,
    send: impl FnOnce(&T) -> Result<(), String>,
    verify: impl FnOnce(&T, &dyn Fn() -> bool) -> bool,
) -> Result<(), String> {
    if !current() {
        return Err(STALE.into());
    }
    let target = preflight()?;
    if !current() {
        return Err(STALE.into());
    }
    send(&target)?;
    if !current() || !verify(&target, &current) || !current() {
        return Err(UNCERTAIN.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn stale_queue_never_queries_or_writes() {
        assert_eq!(once::<()>(|| false, || panic!(), |_| panic!(), |_, _| panic!()), Err(STALE.into()));
    }

    #[test]
    fn suspend_during_preflight_prevents_write() {
        let active = Cell::new(true);
        assert_eq!(once(|| active.get(), || { active.set(false); Ok(()) },
            |_| panic!("must not write"), |_, _| panic!()), Err(STALE.into()));
    }

    #[test]
    fn suspend_after_submission_or_during_last_read_never_reports_success() {
        for changes_during_write in [true, false] {
            let active = Cell::new(true);
            let writes = Cell::new(0);
            let result = once(|| active.get(), || Ok("bound output"), |target| {
                assert_eq!(*target, "bound output");
                writes.set(writes.get() + 1);
                if changes_during_write { active.set(false); }
                Ok(())
            }, |_, guard| {
                assert!(!changes_during_write);
                assert!(guard());
                active.set(false);
                true
            });
            assert_eq!(result, Err(UNCERTAIN.into()));
            assert_eq!(writes.get(), 1);
        }
    }

    #[test]
    fn matching_readback_in_same_session_reports_success() {
        assert_eq!(once(|| true, || Ok(7), |id| { assert_eq!(*id, 7); Ok(()) },
            |id, current| *id == 7 && current()), Ok(()));
    }
}
