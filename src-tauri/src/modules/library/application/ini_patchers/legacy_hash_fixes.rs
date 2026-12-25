//! Declarative legacy hash-swap tables verified from `leotorrez/LeoTools`
//! (`FixKafka15.py`, `FixLisa36.py`, `FixLisaStudent37.py`).

pub(super) struct LegacyHashFixProfile {
    pub(super) pairs: &'static [(&'static str, &'static str)],
}

pub(super) const LEGACY_HASH_FIX_PROFILES: &[LegacyHashFixProfile] = &[
    // Kafka (HSR 1.5)
    LegacyHashFixProfile {
        pairs: &[
            ("deb266a8", "51abd7c9"),
            ("38072744", "17cb3b3e"),
            ("a6813fd5", "190e483a"),
            ("6d45dac8", "e25c6ba9"),
            ("b7401039", "8d847042"),
        ],
    },
    // Lisa (GI 3.6)
    LegacyHashFixProfile {
        pairs: &[
            ("7d8a4e0f", "2a557add"),
            ("de1311ae", "8bfa989d"),
            ("50ae5602", "92b87c71"),
        ],
    },
    // Lisa Sobriquet Under Shade (GI 3.7)
    LegacyHashFixProfile {
        pairs: &[
            ("75e78f78", "37c70461"),
            ("531b64bc", "5db2f8f4"),
            ("3e6a5d39", "d77ffc4f"),
        ],
    },
];
