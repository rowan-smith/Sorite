// Fixture for the native inspector (Phase 3 024): Rust symbols in COFF
// and Mach-O objects.
#![no_std]

#[unsafe(no_mangle)]
pub extern "C" fn plain_add(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

#[inline(never)]
pub fn checked_scale(value: u32, by: u32) -> Option<u32> {
    value.checked_mul(by)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
