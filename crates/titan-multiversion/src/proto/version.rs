//! Known Java Edition protocol versions.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version {
    pub protocol: i32,
}

pub struct VersionInfo {
    pub protocol: i32,
    pub name: &'static str,
}

/// Every version this plugin knows how to speak to a client. The newest is the backend
/// (Pumpkin) version; everything else needs a translator in `translate/`.
pub const KNOWN: &[VersionInfo] = &[
    VersionInfo { protocol: 779, name: "26.4.1" },
    VersionInfo { protocol: 778, name: "26.4" },
    VersionInfo { protocol: 777, name: "26.3" },
    VersionInfo { protocol: 776, name: "26.2" },
    VersionInfo { protocol: 775, name: "26.1" },
    VersionInfo { protocol: 774, name: "1.21.11" },
    VersionInfo { protocol: 773, name: "1.21.9" },
    VersionInfo { protocol: 772, name: "1.21.7" },
    VersionInfo { protocol: 771, name: "1.21.6" },
    VersionInfo { protocol: 770, name: "1.21.5" },
    VersionInfo { protocol: 769, name: "1.21.4" },
    VersionInfo { protocol: 768, name: "1.21.2" },
    VersionInfo { protocol: 767, name: "1.21" },
    VersionInfo { protocol: 766, name: "1.20.5" },
    VersionInfo { protocol: 765, name: "1.20.3" },
    VersionInfo { protocol: 764, name: "1.20.2" },
    VersionInfo { protocol: 763, name: "1.20" },
    VersionInfo { protocol: 762, name: "1.19.4" },
    VersionInfo { protocol: 761, name: "1.19.3" },
    VersionInfo { protocol: 760, name: "1.19.1" },
    VersionInfo { protocol: 759, name: "1.19" },
    VersionInfo { protocol: 758, name: "1.18.2" },
    VersionInfo { protocol: 757, name: "1.18" },
    VersionInfo { protocol: 756, name: "1.17.1" },
    VersionInfo { protocol: 755, name: "1.17" },
    VersionInfo { protocol: 754, name: "1.16.4" },
    VersionInfo { protocol: 753, name: "1.16.3" },
    VersionInfo { protocol: 751, name: "1.16.2" },
    VersionInfo { protocol: 736, name: "1.16.1" },
    VersionInfo { protocol: 735, name: "1.16" },
    VersionInfo { protocol: 578, name: "1.15.2" },
    VersionInfo { protocol: 575, name: "1.15.1" },
    VersionInfo { protocol: 573, name: "1.15" },
    VersionInfo { protocol: 498, name: "1.14.4" },
    VersionInfo { protocol: 490, name: "1.14.3" },
    VersionInfo { protocol: 485, name: "1.14.2" },
    VersionInfo { protocol: 480, name: "1.14.1" },
    VersionInfo { protocol: 477, name: "1.14" },
    VersionInfo { protocol: 404, name: "1.13.2" },
    VersionInfo { protocol: 401, name: "1.13.1" },
    VersionInfo { protocol: 393, name: "1.13" },
    VersionInfo { protocol: 340, name: "1.12.2" },
    VersionInfo { protocol: 338, name: "1.12.1" },
    VersionInfo { protocol: 335, name: "1.12" },
    VersionInfo { protocol: 316, name: "1.11.2" },
    VersionInfo { protocol: 315, name: "1.11" },
    VersionInfo { protocol: 210, name: "1.10.2" },
    VersionInfo { protocol: 110, name: "1.9.4" },
    VersionInfo { protocol: 109, name: "1.9.2" },
    VersionInfo { protocol: 108, name: "1.9.1" },
    VersionInfo { protocol: 107, name: "1.9" },
    VersionInfo { protocol: 47, name: "1.8" },
];

pub const BACKEND: Version = Version { protocol: 779 };

impl Version {
    pub fn name(self) -> String {
        KNOWN
            .iter()
            .find(|v| v.protocol == self.protocol)
            .map_or_else(|| crate::i18n::console("version.protocol", &[("number", &self.protocol.to_string())]), |v| v.name.to_string())
    }
    pub fn from_name(name: &str) -> Option<Version> {
        KNOWN.iter().find(|v| v.name == name).map(|v| Version { protocol: v.protocol })
    }
}
