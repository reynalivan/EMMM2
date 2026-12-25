//! BC7 (modes 0–7) block decoder and strided parallel surface unpacking.

use crate::shared::errors::AppError;
use image::{DynamicImage, RgbaImage};
use rayon::prelude::*;

#[allow(clippy::unreadable_literal)]
const BPTC_PARTITION_P2: [[u8; 16]; 64] = [
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1],
    [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1],
    [0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1],
    [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1, 1],
    [0, 0, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1],
    [0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 0, 1, 1, 1, 1],
    [0, 1, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 0],
    [0, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0],
    [0, 0, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0],
    [0, 1, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 0, 1],
    [0, 0, 1, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0],
    [0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0],
    [0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0],
    [0, 0, 1, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 1, 0, 0],
    [0, 0, 0, 1, 0, 1, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0],
    [0, 1, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 1, 1, 1, 0],
    [0, 0, 1, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0],
    [0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1],
    [0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1],
    [0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0],
    [0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0],
    [0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0],
    [0, 1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0],
    [0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1],
    [0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 0, 1, 0, 1],
    [0, 1, 1, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 1, 0],
    [0, 0, 0, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 0, 0, 0],
    [0, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0, 0],
    [0, 0, 1, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1, 1, 0, 0],
    [0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0],
    [0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 1, 1],
    [0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1],
    [0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0],
    [0, 1, 0, 0, 1, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0],
    [0, 0, 1, 0, 0, 1, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1, 1, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 1, 0, 0, 1, 1, 1, 0, 0, 1, 0, 0],
    [0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1],
    [0, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0],
    [0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0, 0, 1, 1, 0],
    [0, 1, 1, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 0, 0, 1],
    [0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1],
    [0, 1, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1],
    [0, 0, 0, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1],
    [0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0],
    [0, 0, 1, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0],
    [0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 0, 1, 1, 1],
];

const BPTC_PARTITION_P3: [[u8; 16]; 64] = [
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 1, 2, 2, 2, 2],
    [0, 0, 0, 1, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 2, 1],
    [0, 0, 0, 0, 2, 0, 0, 1, 2, 2, 1, 1, 2, 2, 1, 1],
    [0, 2, 2, 2, 0, 0, 2, 2, 0, 0, 1, 1, 0, 1, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2],
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 2, 2, 0, 0, 2, 2],
    [0, 0, 2, 2, 0, 0, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2],
    [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2],
    [0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2],
    [0, 1, 1, 2, 0, 1, 1, 2, 0, 1, 1, 2, 0, 1, 1, 2],
    [0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2],
    [0, 0, 1, 1, 0, 1, 1, 2, 1, 1, 2, 2, 1, 2, 2, 2],
    [0, 0, 1, 1, 2, 0, 0, 1, 2, 2, 0, 0, 2, 2, 2, 0],
    [0, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 2, 1, 1, 2, 2],
    [0, 1, 1, 1, 0, 0, 1, 1, 2, 0, 0, 1, 2, 2, 0, 0],
    [0, 0, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1, 2, 2],
    [0, 0, 2, 2, 0, 0, 2, 2, 0, 0, 2, 2, 1, 1, 1, 1],
    [0, 1, 1, 1, 0, 1, 1, 1, 0, 2, 2, 2, 0, 2, 2, 2],
    [0, 0, 0, 1, 0, 0, 0, 1, 2, 2, 2, 1, 2, 2, 2, 1],
    [0, 0, 0, 0, 0, 0, 1, 1, 0, 1, 2, 2, 0, 1, 2, 2],
    [0, 0, 0, 0, 1, 1, 0, 0, 2, 2, 1, 0, 2, 2, 1, 0],
    [0, 1, 2, 2, 0, 1, 2, 2, 0, 0, 1, 1, 0, 0, 0, 0],
    [0, 0, 1, 2, 0, 0, 1, 2, 1, 1, 2, 2, 2, 2, 2, 2],
    [0, 1, 1, 0, 1, 2, 2, 1, 1, 2, 2, 1, 0, 1, 1, 0],
    [0, 0, 0, 0, 0, 1, 1, 0, 1, 2, 2, 1, 1, 2, 2, 1],
    [0, 0, 2, 2, 1, 1, 0, 2, 1, 1, 0, 2, 0, 0, 2, 2],
    [0, 1, 1, 0, 0, 1, 1, 0, 2, 0, 0, 2, 2, 2, 2, 2],
    [0, 0, 1, 1, 0, 1, 2, 2, 0, 1, 2, 2, 0, 0, 1, 1],
    [0, 0, 0, 0, 2, 0, 0, 0, 2, 2, 1, 1, 2, 2, 2, 1],
    [0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 2, 2, 2],
    [0, 2, 2, 2, 0, 0, 2, 2, 0, 0, 1, 2, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 2, 0, 0, 2, 2, 0, 2, 2, 2],
    [0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0],
    [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0],
    [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0],
    [0, 1, 2, 0, 2, 0, 1, 2, 1, 2, 0, 1, 0, 1, 2, 0],
    [0, 0, 1, 1, 2, 2, 0, 0, 1, 1, 2, 2, 0, 0, 1, 1],
    [0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0, 1, 1],
    [0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2],
    [0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 2, 1, 2, 1, 2, 1],
    [0, 0, 2, 2, 1, 1, 2, 2, 0, 0, 2, 2, 1, 1, 2, 2],
    [0, 0, 2, 2, 0, 0, 1, 1, 0, 0, 2, 2, 0, 0, 1, 1],
    [0, 2, 2, 0, 1, 2, 2, 1, 0, 2, 2, 0, 1, 2, 2, 1],
    [0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 0, 1, 0, 1],
    [0, 0, 0, 0, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1],
    [0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2],
    [0, 2, 2, 2, 0, 1, 1, 1, 0, 2, 2, 2, 0, 1, 1, 1],
    [0, 0, 0, 2, 1, 1, 1, 2, 0, 0, 0, 2, 1, 1, 1, 2],
    [0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1, 2],
    [0, 2, 2, 2, 0, 1, 1, 1, 0, 1, 1, 1, 0, 2, 2, 2],
    [0, 0, 0, 2, 1, 1, 1, 2, 1, 1, 1, 2, 0, 0, 0, 2],
    [0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 2, 2],
    [0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 1, 2],
    [0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 2, 2, 2, 2, 2, 2],
    [0, 0, 2, 2, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 2, 2],
    [0, 0, 2, 2, 1, 1, 2, 2, 1, 1, 2, 2, 0, 0, 2, 2],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2],
    [0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1],
    [0, 2, 2, 2, 1, 2, 2, 2, 0, 2, 2, 2, 1, 2, 2, 2],
    [0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
    [0, 1, 1, 1, 2, 0, 1, 1, 2, 2, 0, 1, 2, 2, 2, 0],
];

const BPTC_ANCHOR_2: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8,
    2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2,
    2, 15, 15, 15, 15, 15, 2, 2, 15,
];

const BPTC_ANCHOR_3A: [u8; 64] = [
    3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6, 8, 5,
    15, 15, 8, 13, 15, 3, 3, 8, 6, 5, 4, 3, 3, 3, 6, 8, 1, 3, 3, 6, 3, 3, 3, 3, 3, 15, 3, 6, 6, 15,
    3, 3, 2, 3,
];

const BPTC_ANCHOR_3B: [u8; 64] = [
    15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3, 15, 6,
    10, 15, 15, 10, 8, 15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15, 15, 15,
    15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8,
];

const WEIGHTS_2: [u16; 4] = [0, 21, 43, 64];
const WEIGHTS_3: [u16; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const WEIGHTS_4: [u16; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn read_bits(&mut self, count: usize) -> u32 {
        let mut val = 0_u32;
        for i in 0..count {
            let byte_idx = self.bit_pos >> 3;
            let bit_idx = self.bit_pos & 7;
            if byte_idx < self.data.len() {
                let bit = ((self.data[byte_idx] >> bit_idx) & 1) as u32;
                val |= bit << i;
            }
            self.bit_pos += 1;
        }
        val
    }
}

#[inline]
fn unquantize_channel(val: u8, bits: u8) -> u8 {
    match bits {
        8 => val,
        b if b >= 4 => {
            let shifted = val << (8 - b);
            shifted | (shifted >> b)
        }
        _ => val,
    }
}

#[inline]
fn interpolate(e0: u8, e1: u8, weight: u16) -> u8 {
    (((64 - weight) * u16::from(e0) + weight * u16::from(e1) + 32) >> 6) as u8
}

struct Bc7ModeInfo {
    ns: usize,
    pb: usize,
    rb: usize,
    isb: usize,
    cb: u8,
    ab: u8,
    epb: bool,
    spb: bool,
    ib: u8,
    ib2: u8,
}

fn bc7_mode_info(mode: usize) -> Option<Bc7ModeInfo> {
    Some(match mode {
        0 => Bc7ModeInfo {
            ns: 3,
            pb: 4,
            rb: 0,
            isb: 0,
            cb: 4,
            ab: 0,
            epb: true,
            spb: false,
            ib: 3,
            ib2: 0,
        },
        1 => Bc7ModeInfo {
            ns: 2,
            pb: 6,
            rb: 0,
            isb: 0,
            cb: 6,
            ab: 0,
            epb: false,
            spb: true,
            ib: 3,
            ib2: 0,
        },
        2 => Bc7ModeInfo {
            ns: 3,
            pb: 6,
            rb: 0,
            isb: 0,
            cb: 5,
            ab: 0,
            epb: false,
            spb: false,
            ib: 2,
            ib2: 0,
        },
        3 => Bc7ModeInfo {
            ns: 2,
            pb: 6,
            rb: 0,
            isb: 0,
            cb: 7,
            ab: 0,
            epb: true,
            spb: false,
            ib: 2,
            ib2: 0,
        },
        4 => Bc7ModeInfo {
            ns: 1,
            pb: 0,
            rb: 2,
            isb: 1,
            cb: 5,
            ab: 6,
            epb: false,
            spb: false,
            ib: 2,
            ib2: 3,
        },
        5 => Bc7ModeInfo {
            ns: 1,
            pb: 0,
            rb: 2,
            isb: 0,
            cb: 7,
            ab: 8,
            epb: false,
            spb: false,
            ib: 2,
            ib2: 2,
        },
        6 => Bc7ModeInfo {
            ns: 1,
            pb: 0,
            rb: 0,
            isb: 0,
            cb: 7,
            ab: 7,
            epb: true,
            spb: false,
            ib: 4,
            ib2: 0,
        },
        7 => Bc7ModeInfo {
            ns: 2,
            pb: 6,
            rb: 0,
            isb: 0,
            cb: 5,
            ab: 5,
            epb: true,
            spb: false,
            ib: 2,
            ib2: 0,
        },
        _ => return None,
    })
}

pub(super) fn decode_bc7_block(block: &[u8; 16]) -> [[u8; 4]; 16] {
    let mut out = [[0_u8; 4]; 16];
    let first_byte = block[0];
    let mode = first_byte.trailing_zeros() as usize;
    let Some(info) = bc7_mode_info(mode) else {
        return out;
    };

    let mut br = BitReader::new(block);
    let _ = br.read_bits(mode + 1);
    let partition = br.read_bits(info.pb) as usize;
    let rotation = br.read_bits(info.rb) as u8;
    let index_sel = br.read_bits(info.isb) as u8;

    let ep_count = info.ns * 2;
    let mut r = [0_u8; 6];
    let mut g = [0_u8; 6];
    let mut b = [0_u8; 6];
    let mut a = [255_u8; 6];

    for slot in r.iter_mut().take(ep_count) {
        *slot = br.read_bits(info.cb as usize) as u8;
    }
    for slot in g.iter_mut().take(ep_count) {
        *slot = br.read_bits(info.cb as usize) as u8;
    }
    for slot in b.iter_mut().take(ep_count) {
        *slot = br.read_bits(info.cb as usize) as u8;
    }
    if info.ab > 0 {
        for slot in a.iter_mut().take(ep_count) {
            *slot = br.read_bits(info.ab as usize) as u8;
        }
    }

    let c_total_bits = info.cb + u8::from(info.epb || info.spb);
    let a_total_bits = if info.ab > 0 {
        info.ab + u8::from(info.epb || info.spb)
    } else {
        0
    };

    if info.epb {
        for idx in 0..ep_count {
            let p = br.read_bits(1) as u8;
            r[idx] = (r[idx] << 1) | p;
            g[idx] = (g[idx] << 1) | p;
            b[idx] = (b[idx] << 1) | p;
            if info.ab > 0 {
                a[idx] = (a[idx] << 1) | p;
            }
        }
    } else if info.spb {
        for s in 0..info.ns {
            let p = br.read_bits(1) as u8;
            for sub in 0..2 {
                let idx = s * 2 + sub;
                r[idx] = (r[idx] << 1) | p;
                g[idx] = (g[idx] << 1) | p;
                b[idx] = (b[idx] << 1) | p;
            }
        }
    }

    for idx in 0..ep_count {
        r[idx] = unquantize_channel(r[idx], c_total_bits);
        g[idx] = unquantize_channel(g[idx], c_total_bits);
        b[idx] = unquantize_channel(b[idx], c_total_bits);
        if info.ab > 0 {
            a[idx] = unquantize_channel(a[idx], a_total_bits);
        }
    }

    let mut primary_indices = [0_u8; 16];
    let mut secondary_indices = [0_u8; 16];

    for pix in 0..16 {
        let subset = match info.ns {
            1 => 0,
            2 => BPTC_PARTITION_P2[partition][pix] as usize,
            _ => BPTC_PARTITION_P3[partition][pix] as usize,
        };
        let is_anchor = match info.ns {
            1 => pix == 0,
            2 => pix == 0 || (subset == 1 && pix == BPTC_ANCHOR_2[partition] as usize),
            _ => {
                pix == 0
                    || (subset == 1 && pix == BPTC_ANCHOR_3A[partition] as usize)
                    || (subset == 2 && pix == BPTC_ANCHOR_3B[partition] as usize)
            }
        };
        let bits = usize::from(info.ib) - usize::from(is_anchor);
        primary_indices[pix] = br.read_bits(bits) as u8;
    }

    if info.ib2 > 0 {
        for (pix, slot) in secondary_indices.iter_mut().enumerate() {
            let bits = usize::from(info.ib2) - usize::from(pix == 0);
            *slot = br.read_bits(bits) as u8;
        }
    }

    let weight_lookup = |bits: u8, idx: u8| -> u16 {
        match bits {
            2 => WEIGHTS_2[(idx as usize) & 3],
            3 => WEIGHTS_3[(idx as usize) & 7],
            4 => WEIGHTS_4[(idx as usize) & 15],
            _ => 0,
        }
    };

    for pix in 0..16 {
        let subset = match info.ns {
            1 => 0,
            2 => BPTC_PARTITION_P2[partition][pix] as usize,
            _ => BPTC_PARTITION_P3[partition][pix] as usize,
        };
        let ep0 = subset * 2;
        let ep1 = ep0 + 1;

        let (color_weight, alpha_weight) = if info.ib2 > 0 {
            if index_sel == 0 {
                (
                    weight_lookup(info.ib, primary_indices[pix]),
                    weight_lookup(info.ib2, secondary_indices[pix]),
                )
            } else {
                (
                    weight_lookup(info.ib2, secondary_indices[pix]),
                    weight_lookup(info.ib, primary_indices[pix]),
                )
            }
        } else {
            let w = weight_lookup(info.ib, primary_indices[pix]);
            (w, w)
        };

        let mut cr = interpolate(r[ep0], r[ep1], color_weight);
        let mut cg = interpolate(g[ep0], g[ep1], color_weight);
        let mut cb = interpolate(b[ep0], b[ep1], color_weight);
        let mut ca = if info.ab > 0 {
            interpolate(a[ep0], a[ep1], alpha_weight)
        } else {
            255
        };

        match rotation {
            1 => std::mem::swap(&mut cr, &mut ca),
            2 => std::mem::swap(&mut cg, &mut ca),
            3 => std::mem::swap(&mut cb, &mut ca),
            _ => {}
        }

        out[pix] = [cr, cg, cb, ca];
    }

    out
}

pub(super) fn decode_bc7_payload_strided(
    src_width: u32,
    src_height: u32,
    payload: &[u8],
    stride: usize,
) -> Result<DynamicImage, AppError> {
    let stride = stride.max(1);
    let src_blocks_x = src_width.div_ceil(4) as usize;
    let src_blocks_y = src_height.div_ceil(4) as usize;
    let needed = src_blocks_x.saturating_mul(src_blocks_y).saturating_mul(16);
    if payload.len() < needed {
        return Err(AppError::Validation(
            "Truncated BC7 DDS surface payload".into(),
        ));
    }

    let out_width = src_width.div_ceil(stride as u32).max(1);
    let out_height = src_height.div_ceil(stride as u32).max(1);
    let out_blocks_x = out_width.div_ceil(4) as usize;
    let out_blocks_y = out_height.div_ceil(4) as usize;
    let band_bytes = (out_width as usize).saturating_mul(4).saturating_mul(4);
    let mut rgba = vec![0_u8; (out_width as usize) * (out_height as usize) * 4];

    let decode_band = |by: usize, band: &mut [u8]| {
        let src_by = (by * stride).min(src_blocks_y.saturating_sub(1));
        for bx in 0..out_blocks_x {
            let src_bx = (bx * stride).min(src_blocks_x.saturating_sub(1));
            let block_off = (src_by * src_blocks_x + src_bx) * 16;
            let Ok(block): Result<[u8; 16], _> = payload[block_off..block_off + 16].try_into()
            else {
                continue;
            };
            let pixels = decode_bc7_block(&block);
            for py in 0..4 {
                let y = by * 4 + py;
                if y >= out_height as usize {
                    continue;
                }
                let row_start = py * (out_width as usize) * 4;
                for px in 0..4 {
                    let x = bx * 4 + px;
                    if x >= out_width as usize {
                        continue;
                    }
                    let dst = row_start + x * 4;
                    if dst + 4 <= band.len() {
                        band[dst..dst + 4].copy_from_slice(&pixels[py * 4 + px]);
                    }
                }
            }
        }
    };

    if out_blocks_x * out_blocks_y >= 256 {
        rgba.par_chunks_mut(band_bytes)
            .enumerate()
            .for_each(|(by, band)| decode_band(by, band));
    } else {
        for (by, band) in rgba.chunks_mut(band_bytes).enumerate() {
            decode_band(by, band);
        }
    }

    let img = RgbaImage::from_raw(out_width, out_height, rgba)
        .ok_or_else(|| AppError::Io("Failed assembling decoded BC7 RGBA buffer".into()))?;
    Ok(DynamicImage::ImageRgba8(img))
}
