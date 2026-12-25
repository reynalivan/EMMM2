//! Verified Global <-> CN character swap tables from
//! `SilentNightSound/GI-Model-Importer/Tools/genshin_swap_global_cn/{all_hash_data.json,remap.json}`.

pub(super) struct GlobalCnCharacterProfile {
    pub(super) global_name: &'static str,
    pub(super) cn_name: &'static str,
    pub(super) global_draw_vb: &'static str,
    pub(super) cn_draw_vb: &'static str,
    pub(super) hash_pairs: &'static [(&'static str, &'static str)],
    pub(super) index_pairs: &'static [(&'static str, &'static str)],
    pub(super) global_to_cn_vg: Option<&'static [u8]>,
    pub(super) cn_to_global_vg: Option<&'static [u8]>,
}

const AMBER_G_TO_CN_VG: &[u8] = &[
    7, 6, 9, 10, 11, 29, 8, 12, 13, 14, 15, 16, 17, 77, 1, 0, 73, 18, 19, 20, 21, 53, 70, 74, 50,
    30, 47, 51, 76, 75, 24, 71, 28, 27, 54, 52, 31, 72, 55, 56, 61, 58, 62, 64, 65, 67, 68, 57, 59,
    60, 63, 66, 69, 48, 26, 25, 49, 32, 33, 38, 35, 39, 41, 42, 44, 45, 34, 36, 37, 40, 43, 46, 22,
    23, 2, 3, 4, 5,
];
const AMBER_CN_TO_G_VG: &[u8] = &[
    15, 14, 74, 75, 76, 77, 1, 0, 6, 2, 3, 4, 7, 8, 9, 10, 11, 12, 17, 18, 19, 20, 72, 73, 30, 55,
    54, 33, 32, 5, 25, 36, 57, 58, 66, 60, 67, 68, 59, 61, 69, 62, 63, 70, 64, 65, 71, 26, 53, 56,
    24, 27, 35, 21, 34, 38, 39, 47, 41, 48, 49, 40, 42, 50, 43, 44, 51, 45, 46, 52, 22, 31, 37, 16,
    23, 29, 28, 13,
];
const JEAN_G_TO_CN_VG: &[u8] = &[
    50, 102, 103, 104, 79, 56, 24, 25, 33, 34, 35, 30, 31, 32, 26, 27, 28, 29, 58, 75, 76, 59, 60,
    61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 52, 51, 6, 7, 10, 11, 12, 13, 2, 3, 81, 98,
    99, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 53, 54, 4, 5, 16, 17, 14, 15,
    8, 9, 19, 18, 0, 1, 21, 23, 20, 22, 47, 48, 49, 43, 44, 45, 46, 40, 41, 42, 36, 37, 38, 39, 55,
    77, 57, 74, 78, 100, 80, 97, 101,
];
const JEAN_CN_TO_G_VG: &[u8] = &[
    76, 77, 44, 45, 66, 67, 38, 39, 72, 73, 40, 41, 42, 43, 70, 71, 68, 69, 75, 74, 80, 78, 81, 79,
    6, 7, 14, 15, 16, 17, 11, 12, 13, 8, 9, 10, 92, 93, 94, 95, 89, 90, 91, 85, 86, 87, 88, 82, 83,
    84, 0, 37, 36, 64, 65, 96, 5, 98, 18, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34,
    35, 99, 19, 20, 97, 100, 4, 102, 46, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62,
    63, 103, 47, 48, 101, 104, 1, 2, 3,
];
const MONA_G_TO_CN_VG: &[u8] = &[
    37, 38, 39, 36, 58, 30, 31, 32, 29, 57, 26, 25, 24, 27, 28, 34, 35, 40, 33, 81, 106, 102, 47,
    43, 46, 44, 42, 41, 45, 105, 104, 60, 54, 53, 20, 83, 56, 55, 21, 15, 10, 16, 11, 5, 23, 0, 6,
    1, 22, 77, 49, 50, 100, 51, 52, 79, 2, 7, 3, 4, 8, 9, 12, 17, 13, 14, 18, 19, 59, 76, 82, 99,
    80, 103, 48, 101, 84, 90, 87, 93, 96, 97, 85, 86, 88, 89, 91, 92, 94, 95, 98, 78, 61, 67, 64,
    70, 73, 74, 62, 63, 65, 66, 68, 69, 71, 72, 75,
];
const MONA_CN_TO_G_VG: &[u8] = &[
    45, 47, 56, 58, 59, 43, 46, 57, 60, 61, 40, 42, 62, 64, 65, 39, 41, 63, 66, 67, 34, 38, 48, 44,
    12, 11, 10, 13, 14, 8, 5, 6, 7, 18, 15, 16, 3, 0, 1, 2, 17, 27, 26, 23, 25, 28, 24, 22, 74, 50,
    51, 53, 54, 33, 32, 37, 36, 9, 4, 68, 31, 92, 98, 99, 94, 100, 101, 93, 102, 103, 95, 104, 105,
    96, 97, 106, 69, 49, 91, 55, 72, 19, 70, 35, 76, 82, 83, 78, 84, 85, 77, 86, 87, 79, 88, 89,
    80, 81, 90, 71, 52, 75, 21, 73, 30, 29, 20,
];

pub(super) const GLOBAL_CN_PROFILES: &[GlobalCnCharacterProfile] = &[
    GlobalCnCharacterProfile {
        global_name: "Rosaria",
        cn_name: "RosariaCN",
        global_draw_vb: "9e1868d9",
        cn_draw_vb: "f3d4a01a",
        hash_pairs: &[
            ("9e1868d9", "f3d4a01a"),
            ("748f40a5", "59a1f8b1"),
            ("4de959bd", "a7bee046"),
            ("06b8fbf5", "86e0d16b"),
            ("5d18b9d6", "851e4de1"),
            ("81b2d0ca", "55280cb0"),
            ("2f19c547", "825c32a0"),
            ("9abde85f", "bd6fcf34"),
            ("743ffc09", "cf7b6deb"),
        ],
        index_pairs: &[("11139", "11025"), ("44088", "46539"), ("45990", "48441")],
        global_to_cn_vg: None,
        cn_to_global_vg: None,
    },
    GlobalCnCharacterProfile {
        global_name: "Amber",
        cn_name: "AmberCN",
        global_draw_vb: "870a7499",
        cn_draw_vb: "da0adf2f",
        hash_pairs: &[
            ("870a7499", "da0adf2f"),
            ("caddc4c6", "7f94e8da"),
            ("ca5bd26e", "f35340d5"),
            ("e3047676", "dbc594b6"),
            ("9976d124", "8cc9274b"),
            ("bc86882f", "f683bcac"),
            ("9e1294dd", "69b6e698"),
        ],
        index_pairs: &[],
        global_to_cn_vg: Some(AMBER_G_TO_CN_VG),
        cn_to_global_vg: Some(AMBER_CN_TO_G_VG),
    },
    GlobalCnCharacterProfile {
        global_name: "Jean",
        cn_name: "JeanCN",
        global_draw_vb: "e6055135",
        cn_draw_vb: "2a29e333",
        hash_pairs: &[
            ("e6055135", "2a29e333"),
            ("191af650", "93bb2522"),
            ("3cb8153c", "d159bf31"),
            ("1722136c", "0ffefb98"),
            ("29835d20", "920c0b3f"),
            ("dba2791d", "6eca0f93"),
            ("0bd77e81", "92ed604c"),
            ("d1ae8efe", "0f9c7705"),
            ("cee17ba5", "617c45a0"),
        ],
        index_pairs: &[],
        global_to_cn_vg: Some(JEAN_G_TO_CN_VG),
        cn_to_global_vg: Some(JEAN_CN_TO_G_VG),
    },
    GlobalCnCharacterProfile {
        global_name: "Mona",
        cn_name: "MonaCN",
        global_draw_vb: "00741928",
        cn_draw_vb: "41f18240",
        hash_pairs: &[
            ("00741928", "41f18240"),
            ("20d0bfab", "ee5ed1dc"),
            ("52f0e9a0", "bad2731b"),
            ("a8191396", "e543af5d"),
            ("ef876207", "ed79ea5b"),
            ("b518c5a5", "0320a4d2"),
            ("0c679d22", "df0f8b90"),
            ("5f873d89", "c043f913"),
            ("29d50a21", "a3369d08"),
        ],
        index_pairs: &[],
        global_to_cn_vg: Some(MONA_G_TO_CN_VG),
        cn_to_global_vg: Some(MONA_CN_TO_G_VG),
    },
];
