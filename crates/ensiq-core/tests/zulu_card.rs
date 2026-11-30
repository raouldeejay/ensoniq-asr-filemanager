use ensiq_core::{default_asr_ids, MediaKind, ZuluCard};
use std::fs;

#[test]
fn test_zulu_card_lists_hd_images_skips_hd3_suggestion() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(root.join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    fs::write(root.join("HD0.img"), b"").expect("hd0");
    fs::write(root.join("HD1-LIBRARY.img"), b"").expect("hd1");
    fs::write(root.join("CD5.iso"), b"").expect("cd5");

    let card = ZuluCard::open(root).expect("open card");
    let images = card.images();
    assert_eq!(images.len(), 3);

    let by_id: std::collections::HashMap<u8, _> = images.iter().map(|i| (i.id, i)).collect();

    let hd0 = by_id.get(&0).expect("HD0");
    assert_eq!(hd0.kind, MediaKind::HardDisk);
    assert!(hd0.path.ends_with("HD0.img"));
    assert_eq!(hd0.label_hint, None);

    let hd1 = by_id.get(&1).expect("HD1");
    assert_eq!(hd1.kind, MediaKind::HardDisk);
    assert!(hd1.path.ends_with("HD1-LIBRARY.img"));
    assert_eq!(hd1.label_hint.as_deref(), Some("LIBRARY"));

    let cd5 = by_id.get(&5).expect("CD5");
    assert_eq!(cd5.kind, MediaKind::CdRom);
    assert!(cd5.path.ends_with("CD5.iso"));
    assert_eq!(cd5.label_hint, None);

    let defaults = default_asr_ids();
    assert!(
        !defaults.contains(&3),
        "default ASR SCSI layout must not suggest ID 3 (sampler)"
    );
}