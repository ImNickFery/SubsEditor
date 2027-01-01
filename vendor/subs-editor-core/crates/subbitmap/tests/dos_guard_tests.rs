//! Security & DoS-resistance regression tests discovered by the 20-worker EXTREME simulator.

use std::time::Instant;
use subbitmap::pgs::{decode_pgs_rle, parse_pgs};

#[test]
fn regression_pgs_huge_dimensions_dos_bomb_rejected_instantly() {
    // Discovered by shard s17_bitmap_codecs (EXTREME iter=20605): a 212-byte crafted `.sup`
    // with ODS width=0xFFFF, height=0xFFFF used to allocate 4.29 GB (`65535*65535` bytes)
    // and spend ~2.9 seconds zero-filling RAM!
    let t0 = Instant::now();
    assert!(decode_pgs_rle(&[0x01, 0x02], 0xFFFF, 0xFFFF).is_empty());
    assert!(decode_pgs_rle(&[0x00, 0x00], 0, 100).is_empty());

    // Build a minimal crafted PGS display set with ODS width=0xFFFF, height=0xFFFF
    let mut sup = Vec::new();
    let push_seg = |dst: &mut Vec<u8>, seg_type: u8, payload: &[u8]| {
        dst.extend_from_slice(b"PG");
        dst.extend_from_slice(&90_000u32.to_be_bytes());
        dst.extend_from_slice(&0u32.to_be_bytes());
        dst.push(seg_type);
        dst.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        dst.extend_from_slice(payload);
    };
    let mut pcs = vec![0u8; 19];
    pcs[10] = 1; // 1 composition object
    push_seg(&mut sup, 0x16, &pcs);

    let mut ods = vec![0u8; 13];
    ods[3] = 0xC0; // first & last
    ods[7] = 0xFF;
    ods[8] = 0xFF; // width = 65535
    ods[9] = 0xFF;
    ods[10] = 0xFF; // height = 65535
    ods[11] = 0x01;
    ods[12] = 0x00;
    push_seg(&mut sup, 0x15, &ods);
    push_seg(&mut sup, 0x80, &[]);

    let cues = parse_pgs(&sup).expect("should parse without error");
    assert!(cues.is_empty(), "oversized 65535x65535 ODS must be safely skipped");
    assert!(
        t0.elapsed().as_millis() < 100,
        "oversized PGS DoS bomb must be rejected in <100ms, took {}ms",
        t0.elapsed().as_millis()
    );
}
