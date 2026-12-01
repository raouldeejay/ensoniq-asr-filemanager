use ensiq_core::FileType;

#[test]
fn test_extended_types_use_giebler_names() {
    assert_eq!(FileType::from_u8(0x03).label(), "instrument");
    assert_eq!(FileType::from_u8(0x02).label(), "dir");
    assert_eq!(FileType::from_u8(0x17).label(), "eps-16 bank");
    assert_eq!(FileType::from_u8(0x18).label(), "effect");
    assert_eq!(FileType::from_u8(0x1A).label(), "eps-16 song");
    assert_eq!(FileType::from_u8(0x1D).label(), "asr song");
    assert_eq!(FileType::from_u8(0x1E).label(), "asr bank");
    assert_eq!(FileType::from_u8(0x1C).label(), "sequence");
    assert_eq!(FileType::from_u8(0x20).label(), "os");
    assert_eq!(FileType::from_u8(0x21).label(), "effect");
    assert_eq!(FileType::from_u8(0x22).label(), "macro");
    assert_eq!(FileType::from_u8(0x23).label(), "other");
}
