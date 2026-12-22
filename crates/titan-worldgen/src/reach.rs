//! How far down and up the worlds reach.
//!
//! Every dimension is kept in the same shape, from the lowest layer any of them has to the
//! highest: the overworld's, 64 below zero to 319 above, unless a data pack has a dimension that
//! goes further. That is settled once, before the first chunk is made.

use std::sync::atomic::{AtomicI32, Ordering};

static LOW: AtomicI32 = AtomicI32::new(-64);
static TALL: AtomicI32 = AtomicI32::new(384);

/// The most layers there may be: 126 sections, so that with one below and one above their light
/// fits 128 bits.
pub const MOST: i32 = 126 * 16;

/// The lowest layer.
#[inline]
pub fn low_y() -> i32 {
    LOW.load(Ordering::Relaxed)
}

/// How many layers there are.
#[inline]
pub fn tall() -> i32 {
    TALL.load(Ordering::Relaxed)
}

/// The highest layer.
#[inline]
pub fn high_y() -> i32 {
    low_y() + tall() - 1
}

/// How many sections of 16 layers there are.
#[inline]
pub fn section_count() -> usize {
    (tall() / 16) as usize
}

/// Has the worlds reach from `low` to `high` at least, as far as they can.
pub fn stretch(low: i32, high: i32) {
    let low = (low & !15).clamp(-2032, low_y());
    let high = (high | 15).clamp(high_y(), 2031).min(low + MOST - 1);
    LOW.store(low, Ordering::Relaxed);
    TALL.store(high - low + 1, Ordering::Relaxed);
}
