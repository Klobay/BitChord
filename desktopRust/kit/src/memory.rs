//! The program's own memory: how much of it is in use, and giving back what isn't.

/// Bytes in use and bytes held for it, where that can be told.
pub fn heap() -> Option<(usize, usize)> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Memory::{GetProcessHeap, HeapSummary, HEAP_SUMMARY};
        let mut s = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
        return HeapSummary(GetProcessHeap().ok()?, 0, &mut s).as_bool().then_some((s.cbAllocated, s.cbCommitted));
    }
    #[cfg(not(windows))]
    None
}
/// Hands back what was let go of but is still held for the next time. For after something large, not while things move.
pub fn tidy() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Memory::*;
        // HEAP_OPTIMIZE_RESOURCES_INFORMATION: its version, and flags.
        let how = [1u32, 0];
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(&how as *const _ as *const _), size_of_val(&how));
        if let Ok(h) = GetProcessHeap() { HeapCompact(h, HEAP_FLAGS(0)); }
    }
}
/// Lets the system have everything that isn't touched for now, as when the window is put away.
pub fn sleep() {
    tidy();
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
