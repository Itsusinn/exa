use super::*;
use crate::archive_io::snapshot_files;

#[test]
fn column_design_must_be_one_complete_message_in_a_valid_archive() {
    let grid = terrain();
    let original = device(EquipmentKind::RefluxColumn);
    let mut saved = archive(&[&original]);
    let dir = crate::test_dir("industry-design");
    let encoded = saved.equipment[0].column_design.clone().unwrap();
    assert_eq!(saved.restore(&grid).unwrap()[&1], original);

    // A named map still encodes one valid design even though the writer emits a tuple.
    saved.equipment[0].column_design =
        Some(rmp_serde::to_vec_named(original.column_design.as_ref().unwrap()).unwrap());
    assert_eq!(saved.restore(&grid).unwrap()[&1], original);

    // Preserve a valid outer header, rkyv layout, geometry and ledger for each case.
    for (case, suffix) in [("nil", &[0xc0][..]), ("second", encoded.as_slice())] {
        let path = dir.path().join(case);
        saved.equipment[0].column_design = Some([encoded.as_slice(), suffix].concat());
        write_new(&path, &saved).unwrap();
        let before = snapshot_files(dir.path());
        let restored = read(&path).unwrap();
        assert_eq!(
            restored.restore(&grid).unwrap_err().to_string(),
            "trailing column design data"
        );
        assert_eq!(snapshot_files(dir.path()), before);
    }
    saved.equipment[0].column_design = Some(encoded[..encoded.len() - 1].to_vec());
    assert!(saved.restore(&grid).is_err());
    saved.equipment[0].column_design = Some(vec![0xc0; 1025]);
    assert_eq!(
        saved.restore(&grid).unwrap_err().to_string(),
        "oversized column design"
    );
}
