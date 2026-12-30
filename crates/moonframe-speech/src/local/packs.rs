//! The languages TinyASR hears, and the packs their models come in: files of
//! huggingface.co/TelegramMessenger/TinyASR at one commit. A pack holds
//! several languages, and one is heard at a time.

/// Where the packs are, pinned.
pub(super) const FROM: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";
/// Tells speech from silence: `silero_vad.onnx.gz`, which each pack needs.
pub(super) const VAD: (u64, &str) = (
    1_936_861,
    "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
);

#[derive(Debug, PartialEq)]
pub(super) struct Language {
    /// What settings and mods call it.
    pub(super) id: &'static str,
    /// What the model calls it.
    pub(super) code: &'static str,
    /// What its speakers call it.
    pub(super) name: &'static str,
    pub(super) pack: &'static str,
}

/// `<name>.tzf.gz`, its bytes and its SHA-256.
pub(super) struct Pack {
    pub(super) name: &'static str,
    pub(super) size: u64,
    pub(super) sha256: &'static str,
}

const fn language(
    id: &'static str,
    code: &'static str,
    name: &'static str,
    pack: &'static str,
) -> Language {
    Language {
        id,
        code,
        name,
        pack,
    }
}

const fn pack(name: &'static str, size: u64, sha256: &'static str) -> Pack {
    Pack { name, size, sha256 }
}

pub(super) const LANGUAGES: &[Language] = &[
    // keep-sorted start
    language("af", "af", "Afrikaans", "nl-sv-no-da-is-af"),
    language("am", "am", "አማርኛ", "am"),
    language("ar", "ar", "العربية", "ar"),
    language("as", "as", "অসমীয়া", "gu-bn-pa-si-or-as"),
    language("az", "az", "Azərbaycanca", "tr-az"),
    language("ba", "ba", "Башҡортса", "tt-ba"),
    language("be", "be", "Беларуская", "be"),
    language("bg", "bg", "Български", "bg-sr-hr-bs-sl-mk"),
    language("bn", "bn", "বাংলা", "bn"),
    language("bs", "bs", "Bosanski", "bg-sr-hr-bs-sl-mk"),
    language("ckb", "ku-Sorani", "کوردی", "ku"),
    language("cs", "cs", "Čeština", "pl-cs-sk"),
    language("da", "da", "Dansk", "nl-sv-no-da-is-af"),
    language("de", "de", "Deutsch", "fr-de"),
    language("el", "el", "Ελληνικά", "el"),
    language("en", "en", "English", "en-ru-uk"),
    language("es", "es", "Español", "en-es-it-pt"),
    language("et", "et", "Eesti", "hu-fi-et"),
    language("fa", "fa", "فارسی", "fa"),
    language("fi", "fi", "Suomi", "hu-fi-et"),
    language("fr", "fr", "Français", "fr-de"),
    language("gu", "gu", "ગુજરાતી", "gu-bn-pa-si-or-as"),
    language("he", "he", "עברית", "he"),
    language("hi", "hi", "हिन्दी", "hi-mr-ur"),
    language("hr", "hr", "Hrvatski", "bg-sr-hr-bs-sl-mk"),
    language("hu", "hu", "Magyar", "hu-fi-et"),
    language("hy", "hy", "Հայերեն", "ka-hy"),
    language("id", "id", "Bahasa Indonesia", "id-ms"),
    language("is", "is", "Íslenska", "nl-sv-no-da-is-af"),
    language("it", "it", "Italiano", "en-es-it-pt"),
    language("ja", "ja", "日本語", "ja"),
    language("ka", "ka", "ქართული", "ka-hy"),
    language("kk", "kk", "Қазақша", "kk-ky"),
    language("km", "km", "ខ្មែរ", "en-km"),
    language("kn", "kn", "ಕನ್ನಡ", "ta-te-kn-ml"),
    language("ko", "ko", "한국어", "ko"),
    language("ku", "ku-Kurmanji", "Kurdî", "ku"),
    language("ky", "ky", "Кыргызча", "kk-ky"),
    language("lo", "lo", "ລາວ", "th-lo"),
    language("lt", "lt", "Lietuvių", "lt-lv"),
    language("lv", "lv", "Latviešu", "lt-lv"),
    language("mk", "mk", "Македонски", "bg-sr-hr-bs-sl-mk"),
    language("ml", "ml", "മലയാളം", "ta-te-kn-ml"),
    language("mn", "mn", "Монгол", "mn"),
    language("mr", "mr", "मराठी", "hi-mr-ur"),
    language("ms", "ms", "Bahasa Melayu", "id-ms"),
    language("my", "my", "မြန်မာ", "my"),
    language("nl", "nl", "Nederlands", "nl-sv-no-da-is-af"),
    language("nn", "no-Nynorsk", "Nynorsk", "nl-sv-no-da-is-af"),
    language("no", "no-Bokmål", "Norsk bokmål", "nl-sv-no-da-is-af"),
    language("or", "or", "ଓଡ଼ିଆ", "gu-bn-pa-si-or-as"),
    language("pa", "pa", "ਪੰਜਾਬੀ", "gu-bn-pa-si-or-as"),
    language("pl", "pl", "Polski", "pl-cs-sk"),
    language("pt", "pt", "Português", "en-es-it-pt"),
    language("ro", "ro", "Română", "ro-sq"),
    language("ru", "ru", "Русский", "en-ru-uk"),
    language("si", "si", "සිංහල", "gu-bn-pa-si-or-as"),
    language("sk", "sk", "Slovenčina", "pl-cs-sk"),
    language("sl", "sl", "Slovenščina", "bg-sr-hr-bs-sl-mk"),
    language("sq", "sq", "Shqip", "ro-sq"),
    language("sr", "sr", "Српски", "bg-sr-hr-bs-sl-mk"),
    language("sr-Latn", "sr_latn", "Srpski", "bg-sr-hr-bs-sl-mk"),
    language("sv", "sv", "Svenska", "nl-sv-no-da-is-af"),
    language("ta", "ta", "தமிழ்", "ta-te-kn-ml"),
    language("te", "te", "తెలుగు", "ta-te-kn-ml"),
    language("tg", "tg", "Тоҷикӣ", "tg"),
    language("th", "th", "ไทย", "th-lo"),
    language("tk", "tk", "Türkmençe", "tk"),
    language("tr", "tr", "Türkçe", "tr-az"),
    language("tt", "tt", "Татарча", "tt-ba"),
    language("uk", "uk", "Українська", "en-ru-uk"),
    language("ur", "ur", "اردو", "hi-mr-ur"),
    language("uz", "uz-Latn", "Oʻzbekcha", "uz"),
    language("uz-Cyrl", "uz-Cyrl", "Ўзбекча", "uz"),
    language("vi", "vi", "Tiếng Việt", "vi"),
    language("yue", "yue", "粵語", "yue"),
    language("zh", "zh-Hans", "简体中文", "zh"),
    language("zh-Hant", "zh-Hant", "繁體中文", "zh"),
    // keep-sorted end
];

pub(super) const PACKS: &[Pack] = &[
    // keep-sorted start
    pack(
        "am",
        36_730_123,
        "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827",
    ),
    pack(
        "ar",
        31_288_180,
        "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3",
    ),
    pack(
        "be",
        36_771_925,
        "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744",
    ),
    pack(
        "bg-sr-hr-bs-sl-mk",
        36_792_910,
        "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189",
    ),
    pack(
        "bn",
        35_834_382,
        "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791",
    ),
    pack(
        "el",
        35_845_004,
        "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361",
    ),
    pack(
        "en-es-it-pt",
        32_201_841,
        "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
    ),
    pack(
        "en-km",
        30_127_841,
        "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590",
    ),
    pack(
        "en-ru-uk",
        33_400_935,
        "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
    ),
    pack(
        "fa",
        35_815_690,
        "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f",
    ),
    pack(
        "fr-de",
        32_274_593,
        "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226",
    ),
    pack(
        "gu-bn-pa-si-or-as",
        38_290_793,
        "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d",
    ),
    pack(
        "he",
        37_799_563,
        "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365",
    ),
    pack(
        "hi-mr-ur",
        31_845_582,
        "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
    ),
    pack(
        "hu-fi-et",
        37_774_766,
        "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353",
    ),
    pack(
        "id-ms",
        31_307_736,
        "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac",
    ),
    pack(
        "ja",
        38_764_152,
        "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7",
    ),
    pack(
        "ka-hy",
        36_813_389,
        "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b",
    ),
    pack(
        "kk-ky",
        37_766_858,
        "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12",
    ),
    pack(
        "ko",
        37_771_646,
        "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
    ),
    pack(
        "ku",
        36_787_158,
        "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8",
    ),
    pack(
        "lt-lv",
        36_807_639,
        "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991",
    ),
    pack(
        "mn",
        36_715_471,
        "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295",
    ),
    pack(
        "my",
        35_838_550,
        "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce",
    ),
    pack(
        "nl-sv-no-da-is-af",
        38_278_216,
        "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234",
    ),
    pack(
        "pl-cs-sk",
        31_813_763,
        "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd",
    ),
    pack(
        "ro-sq",
        36_809_390,
        "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91",
    ),
    pack(
        "ta-te-kn-ml",
        38_749_394,
        "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853",
    ),
    pack(
        "tg",
        36_742_394,
        "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69",
    ),
    pack(
        "th-lo",
        36_804_870,
        "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8",
    ),
    pack(
        "tk",
        36_778_359,
        "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967",
    ),
    pack(
        "tr-az",
        31_313_496,
        "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78",
    ),
    pack(
        "tt-ba",
        37_754_681,
        "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052",
    ),
    pack(
        "uz",
        34_192_838,
        "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546",
    ),
    pack(
        "vi",
        36_794_068,
        "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe",
    ),
    pack(
        "yue",
        39_728_127,
        "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e",
    ),
    pack(
        "zh",
        37_248_428,
        "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59",
    ),
    // keep-sorted end
];
