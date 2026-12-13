use scruple::params::ADDR_VERSION_SQISIGN_L1;
use scruple::types::{Block, Output};

pub const MAX_TAG_BYTES: usize = 32;
pub const TAG_OUTPUT_GRAINS: u64 = 1;

pub fn normalize_tag(raw: &str) -> Option<Vec<u8>> {
    let bytes = raw.trim().as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_TAG_BYTES || !raw.trim().is_ascii() {
        return None;
    }
    if bytes.iter().any(|b| b.is_ascii_control()) {
        return None;
    }
    Some(bytes.to_vec())
}

fn tag_hash(tag: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    hash[..tag.len()].copy_from_slice(tag);
    hash
}

pub fn apply_pool_tag(block: &mut Block, tag: &[u8]) -> bool {
    if tag.is_empty() || tag.len() > MAX_TAG_BYTES {
        return false;
    }
    let Some(coinbase) = block.transactions.first_mut() else {
        return false;
    };
    if !coinbase.is_coinbase() || coinbase.outputs.is_empty() {
        return false;
    }
    let hash = tag_hash(tag);
    if coinbase.outputs.iter().any(|o| o.addr_hash == hash) {
        return false;
    }
    let main = &mut coinbase.outputs[0];
    if main.amount <= TAG_OUTPUT_GRAINS {
        return false;
    }
    main.amount -= TAG_OUTPUT_GRAINS;
    coinbase
        .outputs
        .push(Output::new(ADDR_VERSION_SQISIGN_L1, hash, TAG_OUTPUT_GRAINS));
    block.header.merkle_root = Block::compute_merkle_root(&block.transactions);
    true
}

pub fn read_pool_tag(block: &Block) -> Option<String> {
    let coinbase = block.transactions.first()?;
    if !coinbase.is_coinbase() {
        return None;
    }
    coinbase.outputs.iter().skip(1).find_map(|o| {
        if o.amount != TAG_OUTPUT_GRAINS {
            return None;
        }
        let end = o.addr_hash.iter().rposition(|b| *b != 0)? + 1;
        let text = &o.addr_hash[..end];
        let printable = text.iter().all(|b| b.is_ascii_graphic() || *b == b' ');
        (printable && o.addr_hash[end..].iter().all(|b| *b == 0))
            .then(|| String::from_utf8_lossy(text).into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scruple::types::{BlockHeader, Transaction};

    fn block_with_reward(amount: u64) -> Block {
        let txs = vec![Transaction::new_coinbase(5, [7u8; 32], amount)];
        Block {
            header: BlockHeader {
                version: 1,
                prev_hash: [1u8; 32],
                merkle_root: Block::compute_merkle_root(&txs),
                timestamp: 10,
                target_bits: 0x1f0fffff,
                nonce: 0,
            },
            transactions: txs,
        }
    }

    #[test]
    fn tag_is_added_as_a_one_grain_output_and_total_is_unchanged() {
        let mut block = block_with_reward(100_000_000);
        assert!(apply_pool_tag(&mut block, b"/scruple.eu/"));
        let cb = &block.transactions[0];
        assert_eq!(cb.outputs.len(), 2);
        assert_eq!(cb.outputs[0].amount, 99_999_999);
        assert_eq!(cb.outputs[0].addr_hash, [7u8; 32]);
        assert_eq!(cb.outputs[1].amount, 1);
        assert_eq!(cb.outputs.iter().map(|o| o.amount).sum::<u64>(), 100_000_000);
        assert_eq!(read_pool_tag(&block).as_deref(), Some("/scruple.eu/"));
    }

    #[test]
    fn merkle_root_is_recomputed_so_the_block_stays_consistent() {
        let mut block = block_with_reward(100_000_000);
        let before = block.header.merkle_root;
        assert!(apply_pool_tag(&mut block, b"pool"));
        assert_ne!(block.header.merkle_root, before);
        assert_eq!(
            block.header.merkle_root,
            Block::compute_merkle_root(&block.transactions)
        );
    }

    #[test]
    fn tagged_block_survives_a_wire_round_trip() {
        let mut block = block_with_reward(100_000_000);
        assert!(apply_pool_tag(&mut block, b"/scruple.eu/"));
        let back = Block::from_bytes(&block.to_bytes()).unwrap();
        assert_eq!(read_pool_tag(&back).as_deref(), Some("/scruple.eu/"));
        assert_eq!(back.header.merkle_root, Block::compute_merkle_root(&back.transactions));
    }

    #[test]
    fn tagging_twice_or_with_too_little_reward_is_refused() {
        let mut block = block_with_reward(100_000_000);
        assert!(apply_pool_tag(&mut block, b"pool"));
        assert!(!apply_pool_tag(&mut block, b"pool"));
        assert_eq!(block.transactions[0].outputs.len(), 2);
        let mut tiny = block_with_reward(1);
        assert!(!apply_pool_tag(&mut tiny, b"pool"));
        assert_eq!(tiny.transactions[0].outputs.len(), 1);
    }

    #[test]
    fn untagged_block_reads_as_no_tag() {
        assert_eq!(read_pool_tag(&block_with_reward(100)), None);
    }

    #[test]
    fn tag_text_is_validated() {
        assert_eq!(normalize_tag("  /scruple.eu/ ").unwrap(), b"/scruple.eu/");
        assert!(normalize_tag("").is_none());
        assert!(normalize_tag("   ").is_none());
        assert!(normalize_tag(&"x".repeat(33)).is_none());
        assert!(normalize_tag(&"x".repeat(32)).is_some());
        assert!(normalize_tag("caf\u{e9}").is_none());
        assert!(normalize_tag("a\nb").is_none());
    }
}
