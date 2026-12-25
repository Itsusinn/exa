use exa_codec::distant::valid_blocks;

#[test]
fn exact_length_including_empty_and_extreme_expectations() {
    assert!(valid_blocks(0, &[]));
    assert!(!valid_blocks(0, &[0]));
    assert!(!valid_blocks(usize::MAX, &[0]));
    for n in [1, 8192, 16384, 32768] {
        let blocks = vec![23; n + 1];
        assert!(valid_blocks(n, &blocks[..n]));
        assert!(!valid_blocks(n, &blocks[..n - 1]));
        assert!(!valid_blocks(n, &blocks));
    }
}

#[test]
fn every_byte_at_each_position_of_a_short_slice() {
    for i in 0..7 {
        let mut blocks = [0, 23, 1, 22, 2, 21, 3];
        for id in 0..=u8::MAX {
            blocks[i] = id;
            assert_eq!(valid_blocks(7, &blocks), id < 57);
        }
    }
}
