//! The process's physical footprint, and giving freed memory back.
//!
//! `phys_footprint` is the figure Activity Monitor shows as Memory: the
//! process's dirty memory, compressed memory and memory-mapped files it has
//! written. It is read from the kernel with `task_info(TASK_VM_INFO)`.

/// `TASK_VM_INFO` in `<mach/task_info.h>`.
const TASK_VM_INFO: libc::task_flavor_t = 22;
/// The first 38 32-bit words of `task_vm_info_data_t` (revision 1), the last
/// two of which hold `phys_footprint`. The structure is packed to 4 bytes,
/// so a word buffer has its layout and alignment.
const TASK_VM_INFO_REV1_COUNT: libc::mach_msg_type_number_t = 38;
const PHYS_FOOTPRINT_WORD: usize = 36;

/// The physical footprint in bytes, or `None` if the kernel refuses.
#[must_use]
pub fn phys_footprint() -> Option<u64> {
    let mut words = [0_u32; TASK_VM_INFO_REV1_COUNT as usize];
    let mut count = TASK_VM_INFO_REV1_COUNT;
    // SAFETY: `words` is writable storage for `count` 32-bit words, the
    // layout `task_info` writes for this flavour and count; `count` is read
    // and written by the call, which does not keep either pointer.
    #[allow(unsafe_code)]
    #[allow(
        deprecated,
        reason = "libc points to the mach2 crate; one task_info call does not justify a new dependency"
    )]
    let result = unsafe {
        libc::task_info(
            libc::mach_task_self(),
            TASK_VM_INFO,
            words.as_mut_ptr().cast(),
            &raw mut count,
        )
    };
    if result != libc::KERN_SUCCESS || count < TASK_VM_INFO_REV1_COUNT {
        return None;
    }
    Some(u64::from(words[PHYS_FOOTPRINT_WORD]) | (u64::from(words[PHYS_FOOTPRINT_WORD + 1]) << 32))
}

// SAFETY: the declaration matches `<malloc/malloc.h>`.
#[allow(unsafe_code)]
unsafe extern "C" {
    /// `<malloc/malloc.h>`: asks a zone (or every zone, for a null zone) to
    /// return free memory to the system; `goal` 0 means as much as it can.
    fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: libc::size_t) -> libc::size_t;
}

/// Asks every malloc zone to give its free pages back. Returns the bytes
/// released.
pub fn trim_heap() -> usize {
    // SAFETY: a null zone means every zone, and a goal of 0 means as much as
    // possible; the call has no other inputs.
    #[allow(unsafe_code)]
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{phys_footprint, trim_heap};

    /// Touching 64 MiB must raise the footprint by most of it, so the word
    /// read is `phys_footprint` and not a neighbouring field.
    #[test]
    fn the_footprint_grows_with_touched_memory() -> Result<(), String> {
        const BLOCK: usize = 64 << 20;
        let before = phys_footprint().ok_or("task_info refused")?;
        let block = std::hint::black_box(vec![1_u8; BLOCK]);
        let during = phys_footprint().ok_or("task_info refused")?;
        drop(block);
        let _ = trim_heap();
        let grew = during.saturating_sub(before);
        if grew < (BLOCK as u64) * 3 / 4 {
            return Err(format!(
                "touching {BLOCK} bytes raised the footprint by {grew} ({before} to {during})"
            ));
        }
        Ok(())
    }
}
