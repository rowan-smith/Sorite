//! How the types of Rust lie in memory. Built by layout.sh. What the
//! compiler itself says of them is checked at the end.
#![no_std]
#![allow(dead_code)]
use core::num::NonZeroU32;

pub struct Order<'a> {
    paid: bool,
    total: u64,
    cups: u16,
    note: Option<&'a str>,
}
#[repr(C)]
pub struct Wire {
    kind: u8,
    len: u32,
    tag: u8,
}
#[repr(C, packed)]
pub struct Tight {
    kind: u8,
    len: u32,
}
#[repr(align(64))]
pub struct Line {
    v: u32,
}
#[repr(C)]
pub union Bits {
    f: f32,
    b: [u8; 8],
}
pub enum Shape {
    Dot,
    Circle { r: f64 },
    Rect { w: f32, h: f32, wire: Wire },
    Id(NonZeroU32),
}
#[repr(u8)]
pub enum Small {
    A,
    B = 7,
    C,
}
pub struct Empty;
pub struct Pair<T, U> {
    a: T,
    b: U,
}

#[unsafe(no_mangle)]
pub extern "C" fn all(
    a: &Order,
    b: &Wire,
    c: &Tight,
    d: &Line,
    e: &Bits,
    f: &Shape,
    g: &Small,
    h: &Pair<u8, Pair<u64, Empty>>,
    i: &Option<NonZeroU32>,
) -> usize {
    size_of_val(a)
        + size_of_val(b)
        + size_of_val(c)
        + size_of_val(d)
        + size_of_val(e)
        + size_of_val(f)
        + size_of_val(g)
        + size_of_val(h)
        + size_of_val(i)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

use core::mem::{align_of, offset_of, size_of};
type Two = Pair<u8, Pair<u64, Empty>>;
const _: () = {
    assert!(size_of::<Order>() == 32 && align_of::<Order>() == 8);
    assert!(offset_of!(Order, total) == 0 && offset_of!(Order, note) == 8);
    assert!(offset_of!(Order, cups) == 24 && offset_of!(Order, paid) == 26);
    assert!(size_of::<Wire>() == 12 && offset_of!(Wire, len) == 4 && offset_of!(Wire, tag) == 8);
    assert!(size_of::<Tight>() == 5 && align_of::<Tight>() == 1 && offset_of!(Tight, len) == 1);
    assert!(size_of::<Line>() == 64 && align_of::<Line>() == 64);
    assert!(size_of::<Bits>() == 8 && align_of::<Bits>() == 4);
    assert!(size_of::<Shape>() == 24 && align_of::<Shape>() == 8);
    assert!(size_of::<Small>() == 1 && size_of::<Empty>() == 0);
    assert!(size_of::<Two>() == 16 && offset_of!(Two, a) == 8 && offset_of!(Two, b) == 0);
    assert!(size_of::<Option<NonZeroU32>>() == 4);
};
