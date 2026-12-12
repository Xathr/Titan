//! Login helpers: name validation and offline UUIDs.

use md5::{Digest, Md5};
use uuid::Uuid;

/// Vanilla accepts 1-16 printable ASCII characters without spaces.
pub fn is_valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| (33..=126).contains(&b))
}

/// The UUID vanilla assigns to a player on an offline-mode server:
/// a version-3 style UUID over the MD5 of `OfflinePlayer:<name>`.
pub fn offline_uuid(name: &str) -> Uuid {
    let hash: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    uuid::Builder::from_md5_bytes(hash).into_uuid()
}

/// Stand-in for a verified profile in builds without online mode, so the
/// login code reads the same either way. It is never constructed.
#[cfg(not(feature = "online"))]
pub struct Verified {
    pub uuid: uuid::Uuid,
    pub name: String,
    pub properties: Vec<titan_protocol::packets::login::Property>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla() {
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    #[test]
    fn name_validation() {
        assert!(is_valid_name("Steve_01"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name("has space"));
        assert!(!is_valid_name("waytoolongplayername"));
        assert!(!is_valid_name("ünï"));
    }
}
