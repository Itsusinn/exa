//! See client/src/presentation/near/vegetation.rs for categories, capacities, occlusion, coordinates and tests.
use super::vector;
use exa_client::presentation::near::Anchors;
use godot::prelude::*;

pub(super) fn attach(anchors: Anchors, data: &mut VarDictionary) {
    if anchors.is_empty() {
        return;
    }
    let mut groups = VarDictionary::new();
    for (name, points) in anchors.into_groups() {
        let mut packed = PackedVector3Array::new();
        packed.resize(points.len());
        for (out, p) in packed.as_mut_slice().iter_mut().zip(points) {
            *out = vector(p);
        }
        groups.set(name, &packed);
    }
    data.set("vegetation", &groups);
}
