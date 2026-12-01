use ensiq_core::decode_hfe;
use std::fs;

/// One cylinder, head 0, sector 0, 512 bytes of 0x11, stored as HxC PIC MFM.
fn write_one_sector_hfe(path: &std::path::Path, payload: &[u8; 512]) {
    let mut bits: Vec<u8> = Vec::new();
    let mut prev = 0u8;
    let push_mfm = |bits: &mut Vec<u8>, bytes: &[u8], prev: &mut u8| {
        for &byte in bytes {
            for shift in (0..8).rev() {
                let bit = (byte >> shift) & 1;
                let clock = u8::from(bit == 0 && *prev == 0);
                bits.push(clock);
                bits.push(bit);
                *prev = bit;
            }
        }
    };
    for _ in 0..12 {
        push_mfm(&mut bits, &[0x00], &mut prev);
    }
    for _ in 0..3 {
        for shift in (0..16).rev() {
            bits.push(((0x4489u16 >> shift) & 1) as u8);
        }
        prev = 1;
    }
    push_mfm(&mut bits, &[0xFE, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00], &mut prev);
    for _ in 0..8 {
        push_mfm(&mut bits, &[0x4E], &mut prev);
    }
    for _ in 0..12 {
        push_mfm(&mut bits, &[0x00], &mut prev);
    }
    for _ in 0..3 {
        for shift in (0..16).rev() {
            bits.push(((0x4489u16 >> shift) & 1) as u8);
        }
        prev = 1;
    }
    let mut data = vec![0xFB];
    data.extend_from_slice(payload);
    data.extend_from_slice(&[0x00, 0x00]);
    push_mfm(&mut bits, &data, &mut prev);

    let mut side = Vec::new();
    let mut acc = 0u8;
    let mut n = 0;
    for bit in bits {
        acc = (acc << 1) | bit;
        n += 1;
        if n == 8 {
            side.push(acc.reverse_bits());
            acc = 0;
            n = 0;
        }
    }
    if n != 0 {
        acc <<= 8 - n;
        side.push(acc.reverse_bits());
    }
    while side.len() % 256 != 0 {
        side.push(0);
    }
    let mut track = Vec::new();
    for chunk in side.chunks(256) {
        track.extend_from_slice(chunk);
        track.extend_from_slice(&[0u8; 256]);
    }
    while track.len() % 512 != 0 {
        track.push(0);
    }

    let mut file = vec![0u8; 1024 + track.len()];
    file[..8].copy_from_slice(b"HXCPICFE");
    file[9] = 1;
    file[10] = 2;
    file[12] = 0xFA;
    file[16] = 7;
    file[18] = 1;
    file[512] = 2;
    let len = track.len() as u16;
    file[514] = len as u8;
    file[515] = (len >> 8) as u8;
    file[1024..1024 + track.len()].copy_from_slice(&track);
    fs::write(path, file).unwrap();
}

#[test]
fn test_decode_hfe_sector_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.hfe");
    let payload = [0x11u8; 512];
    write_one_sector_hfe(&path, &payload);
    let image = decode_hfe(&path).unwrap();
    assert!(image.len() >= 512);
    assert_eq!(&image[..512], &payload);
}
