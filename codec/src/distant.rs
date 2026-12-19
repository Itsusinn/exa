//! Validate the borrowed block bytes of one already decoded distant tile.
use vest_lib::{core::exec::fns::Pred, prelude::*};

use exa_model::block::valid_block;

verus! {

/* Refine the whole borrowed slice once, preserving the first-invalid-ID exit.
 * Origin Rust: <none; new executable code>
 */
struct BlockIds;

impl SpecPred<Seq<u8>> for BlockIds {
    open spec fn apply(&self, blocks: Seq<u8>) -> bool {
        forall|i:int| 0 <= i < blocks.len() ==> #[trigger] blocks[i] < 52
    }
}

impl Pred<&[u8]> for BlockIds {
    // Keep the scan separate from Vest error handling on the release hot path.
    #[inline(never)]
    fn test(&self, value: &&[u8]) -> bool {
        let blocks = *value;
        let mut i = 0;
        while i < blocks.len()
            invariant
                blocks@ == value.deep_view(),
                i <= blocks.len(),
                forall|j:int| 0 <= j < i ==> #[trigger] blocks@[j] < 52,
            decreases blocks.len() - i,
        {
            if !valid_block(blocks[i]) {
                assert(blocks@[i as int] >= 52);
                return false;
            }
            i += 1;
        }
        true
    }
}

}

/* Varied parses prefixes. Reject wrong lengths before scanning even a valid prefix.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(r =>
    ensures r == (blocks@.len() == expected
        && forall|i:int| 0 <= i < blocks@.len() ==> #[trigger] blocks@[i] < 52),
)]
pub fn valid_blocks(expected: usize, blocks: &[u8]) -> bool {
    if blocks.len() != expected {
        return false;
    }
    proof! { assert(blocks@[..expected] =~= blocks@); }
    match Refined(Varied(expected), BlockIds).parse(&blocks) {
        Ok((used, _)) => used == blocks.len(),
        Err(_) => false,
    }
}
