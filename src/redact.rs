pub fn mask_address(addr: &str) -> String {
    if addr.len() <= 12 {
        return "(address)".to_owned();
    }
    format!("{}...{}", &addr[..6], &addr[addr.len() - 4..])
}

pub fn mask_secret(value: &str) -> String {
    if value.is_empty() {
        "(none)".to_owned()
    } else {
        "(redacted)".to_owned()
    }
}

pub fn mask_path(path: &std::path::Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_payout_address_never_survives_the_mask() {
        let addr = "xsl1p3qy9l5v8x2f4k6d0s7n3j2h5g1c0b9a8z7y6x5w4v3u2t1s0r9q8p7o6n5m4l3k2j1h0g";
        let masked = mask_address(addr);
        assert!(!masked.contains(addr));
        assert!(masked.starts_with("xsl1p3"));
    }

    #[test]
    fn a_short_or_weird_address_becomes_a_placeholder() {
        assert_eq!(mask_address("xsl1"), "(address)");
        assert_eq!(mask_address(""), "(address)");
    }

    #[test]
    fn secrets_become_one_word() {
        assert_eq!(mask_secret("hunter2"), "(redacted)");
        assert_eq!(mask_secret(""), "(none)");
    }
}