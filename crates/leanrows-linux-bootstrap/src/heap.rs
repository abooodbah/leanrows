//! Returning freed heap memory to the system.

/// Asks glibc to return freed heap memory to the system with
/// `malloc_trim(0)`. Returns whether that call was made: `true` on Linux
/// with glibc, `false` elsewhere, where this does nothing.
#[must_use]
pub fn trim_heap() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim` is thread-safe in glibc. It releases only free
        // pages at the top of the heap and in arenas, so no live allocation is
        // moved or invalidated.
        #[allow(unsafe_code)]
        let _ = unsafe { libc::malloc_trim(0) };
        true
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn trim_heap_calls_malloc_trim_only_on_glibc() {
        let called = super::trim_heap();
        assert_eq!(called, cfg!(all(target_os = "linux", target_env = "gnu")));
    }

    /// Resident memory from `/proc/self/status`, in bytes.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn resident_bytes() -> Result<u64, Box<dyn std::error::Error>> {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let line = status
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .ok_or("VmRSS is missing")?;
        let kib: u64 = line
            .split_whitespace()
            .nth(1)
            .ok_or("VmRSS has no value")?
            .parse()?;
        Ok(kib * 1024)
    }

    /// Freed blocks below the heap's last live allocation stay resident
    /// until `malloc_trim` gives their pages back.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn trim_heap_gives_freed_heap_pages_back() -> Result<(), Box<dyn std::error::Error>> {
        // 64 KiB is below glibc's 128 KiB mmap threshold, so these come from
        // the heap, and 1,024 of them are 64 MiB.
        const BLOCK: usize = 64 * 1024;
        const BLOCKS: usize = 1024;
        let mut blocks: Vec<Vec<u8>> = (0..BLOCKS).map(|_| vec![1_u8; BLOCK]).collect();
        // A live block after them keeps free() from trimming the heap top.
        let fence = vec![1_u8; BLOCK];
        blocks.clear();
        blocks.shrink_to_fit();

        let before = resident_bytes()?;
        assert!(super::trim_heap());
        let after = resident_bytes()?;
        drop(fence);
        let released = before.saturating_sub(after);
        assert!(
            released >= 32 * 1024 * 1024,
            "trim_heap released {released} bytes (resident {before} -> {after})"
        );
        Ok(())
    }
}
