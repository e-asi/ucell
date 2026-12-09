use super::mix;
use std::hint::black_box;

fn packet(word: u16) -> Vec<u8> {
    let [low, high] = word.to_le_bytes();
    vec![202, 3, low, high, low, 201, 17]
}

fn decode_packet(data: &[u8]) -> u64 {
    match data {
        [202, 3, low, high, a, b, c] => {
            u64::from(u16::from_le_bytes([*low, *high]))
                + u64::from(*a) * 3
                + u64::from(*b) * 5
                + u64::from(*c) * 7
        }
        _ => 0,
    }
}

pub fn binary_match(n: u64, seed: u64) -> u64 {
    let packets = [
        packet(seed as u16),
        vec![203, 3, 0, 0, 1, 201, 17],
        packet((seed + 1) as u16),
        vec![202, 4, 0, 0, 1, 201, 17],
    ];
    (0..n)
        .map(|i| decode_packet(black_box(&packets[((i + seed) & 3) as usize])))
        .sum()
}

fn digest_bytes(data: &[u8]) -> u64 {
    data.iter()
        .fold(data.len() as u64, |sum, byte| mix(sum, u64::from(*byte)))
}

pub fn binary_construct(n: u64, seed: u64) -> u64 {
    (0..n).fold(0, |sum, i| {
        let data = packet((i * 257 + seed) as u16);
        mix(sum, digest_bytes(black_box(&data)))
    })
}

pub fn binary_append_byte(n: u64, seed: u64) -> u64 {
    let mut data = Vec::new();
    for i in 0..n {
        data.push((i + seed) as u8);
    }
    digest_bytes(&data)
}

pub fn binary_append_chunk(n: u64, seed: u64) -> u64 {
    let mut data = Vec::new();
    for i in 0..n {
        let word = (i * 257 + seed) as u16;
        let [low, high] = word.to_le_bytes();
        let [other_high, other_low] = (!word).to_be_bytes();
        data.extend_from_slice(&[low, high, other_high, other_low]);
    }
    digest_bytes(&data)
}
