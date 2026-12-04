//! Spor sekmesi: dahili spor fikstürü (Futbol, Basketbol, Motor Sporları) + kullanıcının
//! eklediği `sports` addon'larından otomatik kaynak eşleştirme.
//!
//! Film & Dizi'deki Cinemeta + addon mimarisiyle aynı ayrım:
//! - Fikstür, takım armaları ve yarış takvimi hiçbir harici addon kurulu olmasa da genel
//!   spor üstveri servislerinden (ESPN / EuroLeague) doğrudan gelir.
//! - Her maça/yarışa deterministik bir ortak kimlik (`football:2026-12-04:galatasaray-caykur-rizespor`,
//!   `motorsport:2026-12-06:abu-dhabi-gp`) verilir.
//! - Kullanıcı maça tıkladığında kurulu `sports` addon'larına `/stream/sports/<id>.json`
//!   isteği atılır; yalnız doğrudan http(s) akışlar listelenir ve kaliteye göre sıralanır.
//! - Odada video adresi değil maç kimliği paylaşılır (`media.kind: "match"`, p0.29):
//!   herkes aynı maçı kendi addon'undan açar, oda saati ortaktır.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

use crate::addons::{get_json, Addon, Extra};
use crate::i18n::{en as is_en, trs};

/// Spor kataloglarının ve kaynak isteklerinin tipi.
pub const SPORTS: &str = "sports";
/// Dahili fikstür kataloglarının `addon` alanı.
pub const BUILTIN: &str = "builtin";

const ESPN_BASE: &str = "https://site.api.espn.com/apis/site/v2/sports";
const EUROLEAGUE_BASE: &str = "https://feeds.incrowdsports.com/provider/euroleague-feeds/v2";
const FEED_TTL: Duration = Duration::from_secs(600);
const MATCH_TTL: Duration = Duration::from_secs(300);

/// Addon spor sunuyor mu (`types` içinde `sports` ya da `sports` katalogu var).
pub fn is_sport(a: &Addon) -> bool {
    !a.catalogs.is_empty() || a.types.iter().any(|t| t == SPORTS)
}

fn offers(a: &Addon, resource: &str) -> bool {
    a.resources.is_empty() || a.resources.iter().any(|r| r == resource)
}

pub fn addons(dir: &Path) -> Vec<Addon> {
    crate::addons::load(dir)
        .into_iter()
        .filter(is_sport)
        .collect()
}

/// Odada `match` medyası geldiğinde bu bilgisayarda spor kaynağı çözebilecek addon var mı.
pub fn can_open_room_match(app: &tauri::AppHandle) -> bool {
    dir(app).is_ok_and(|d| !addons(&d).is_empty())
}

/// Katalog tipi: kısa, küçük harf (`sports`).
pub fn valid_kind(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Maç kimliği (`football:2026-12-04:galatasaray-rizespor`): boşluksuz, en çok 200 bayt,
/// yol ayırıcısız. Sunucudaki `matchID` ile aynı kural.
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#'))
}

/// URL yol parçası için yüzde kodlama.
fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------- deterministik maç kimliği

const TEAM_NOISE: &[&str] = &[
    "fc", "cf", "sc", "sk", "fk", "ac", "as", "afc", "bk", "bc", "jk", "sv", "tsg", "vfb", "vfl",
    "rc", "rcd", "ud", "cd", "ssc", "bsc", "ogc", "osc", "aj", "kv", "krc", "rsc", "gnk", "nk",
    "hnk", "pfc", "kk", "cb", "1899", "1903", "1904", "1905", "1907", "04", "05", "07", "09",
];

const GP_MULTI_SPONSORS: &[&[&str]] = &[
    &["qatar", "airways"],
    &["etihad", "airways"],
    &["gulf", "air"],
    &["crypto", "com"],
    &["msc", "cruises"],
    &["singapore", "airlines"],
    &["tag", "heuer"],
    &["louis", "vuitton"],
    &["moet", "chandon"],
    &["dell", "technologies"],
    &["formula", "1"],
];

const GP_SINGLE_SPONSORS: &[&str] = &[
    "heineken", "aramco", "stc", "lenovo", "aws", "pirelli", "rolex", "petronas", "f1",
];

/// Türkçe ve Avrupa aksanlı harfleri düz küçük ASCII'ye indirger; ayırıcıları boşluk yapar.
pub fn fold_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            'A'..='Z' => out.push(c.to_ascii_lowercase()),
            'Ç' | 'ç' | 'Ć' | 'ć' | 'Č' | 'č' => out.push('c'),
            'Ğ' | 'ğ' => out.push('g'),
            'İ' | 'ı' | 'Í' | 'í' | 'Ì' | 'ì' | 'Î' | 'î' | 'Ï' | 'ï' => out.push('i'),
            'Ö' | 'ö' | 'Ó' | 'ó' | 'Ò' | 'ò' | 'Ô' | 'ô' | 'Õ' | 'õ' | 'Ø' | 'ø' => {
                out.push('o')
            }
            'Ş' | 'ş' | 'Š' | 'š' => out.push('s'),
            'Ü' | 'ü' | 'Ú' | 'ú' | 'Ù' | 'ù' | 'Û' | 'û' => out.push('u'),
            'Á' | 'á' | 'À' | 'à' | 'Â' | 'â' | 'Ä' | 'ä' | 'Ã' | 'ã' | 'Å' | 'å' => {
                out.push('a')
            }
            'É' | 'é' | 'È' | 'è' | 'Ê' | 'ê' | 'Ë' | 'ë' => out.push('e'),
            'Ñ' | 'ñ' => out.push('n'),
            'Ý' | 'ý' | 'Ÿ' | 'ÿ' => out.push('y'),
            'Ž' | 'ž' => out.push('z'),
            'Ł' | 'ł' => out.push('l'),
            'Đ' | 'đ' => out.push('d'),
            'ß' => out.push_str("ss"),
            'Æ' | 'æ' => out.push_str("ae"),
            'Œ' | 'œ' => out.push_str("oe"),
            _ => out.push(' '),
        }
    }
    out
}

fn tokens_dedup(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in fold_ascii(s).split_whitespace() {
        if out.last().map(String::as_str) != Some(tok) {
            out.push(tok.to_string());
        }
    }
    out
}

/// Takım adından temiz slug (`"Galatasaray SK"` → `"galatasaray"`, `"SC Paderborn 07"` → `"paderborn"`).
pub fn team_slug(name: &str) -> String {
    let raw = tokens_dedup(name);
    let clean: Vec<&str> = raw
        .iter()
        .map(String::as_str)
        .filter(|t| !TEAM_NOISE.contains(t))
        .collect();
    if clean.is_empty() {
        raw.join("-")
    } else {
        clean.join("-")
    }
}

/// Motor sporları yarış adından sponsor ön eklerini atıp `grand prix` → `gp` yapar.
pub fn motorsport_slug(name: &str) -> String {
    let raw = tokens_dedup(name);
    let mut toks: Vec<&str> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if i + 1 < raw.len()
            && ((raw[i] == "grand" && raw[i + 1] == "prix")
                || (raw[i] == "gran" && raw[i + 1] == "premio"))
        {
            toks.push("gp");
            i += 2;
        } else {
            toks.push(&raw[i]);
            i += 1;
        }
    }
    if let Some(gp_pos) = toks.iter().position(|&t| t == "gp") {
        let mut start = 0;
        loop {
            let rem = gp_pos.saturating_sub(start);
            if rem <= 1 {
                break;
            }
            if let Some(phrase) = GP_MULTI_SPONSORS
                .iter()
                .find(|p| rem > p.len() && toks[start..start + p.len()] == ***p)
            {
                start += phrase.len();
                continue;
            }
            if GP_SINGLE_SPONSORS.contains(&toks[start]) {
                start += 1;
                continue;
            }
            break;
        }
        toks = toks[start..].to_vec();
    }
    toks.join("-")
}

/// Takım sporları için deterministik maç kimliği (`football:2026-12-04:galatasaray-caykur-rizespor`).
pub fn build_team_match_id(category: &str, date_ymd: &str, home: &str, away: &str) -> String {
    let h = team_slug(home);
    let a = team_slug(away);
    format!("{category}:{date_ymd}:{h}-{a}")
}

/// Motor sporları için deterministik yarış/seans kimliği (`motorsport:2026-12-06:abu-dhabi-gp`).
pub fn build_motorsport_id(date_ymd: &str, event_name: &str, session: Option<&str>) -> String {
    let base = format!("motorsport:{date_ymd}:{}", motorsport_slug(event_name));
    match session
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "race")
    {
        Some(s) => format!("{base}:{s}"),
        None => base,
    }
}

// ---------------------------------------------------------------- UTC takvim yardımcıları

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m, d)
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `"2026-12-04T17:00Z"` ya da `"2026-12-04"` → UTC epoch saniyesi.
fn parse_iso_secs(iso: &str) -> Option<i64> {
    let s = iso.trim();
    if s.len() < 10 || s.as_bytes()[4] != b'-' || s.as_bytes()[7] != b'-' {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = days_from_civil(y, m, d) * 86_400;
    if let Some(rest) = s
        .get(11..)
        .filter(|r| r.len() >= 5 && r.as_bytes()[2] == b':')
    {
        let hh: i64 = rest[0..2].parse().unwrap_or(0);
        let mm: i64 = rest[3..5].parse().unwrap_or(0);
        let ss: i64 = rest.get(6..8).and_then(|x| x.parse().ok()).unwrap_or(0);
        secs += hh * 3600 + mm * 60 + ss;
    }
    Some(secs)
}

fn shift_ym(y: i32, m: u32, delta: i32) -> (i32, u32) {
    let total = y * 12 + (m as i32 - 1) + delta;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    (ny, nm)
}

fn ym_str(y: i32, m: u32) -> String {
    format!("{y:04}{m:02}")
}

fn iso_ymd(iso: &str) -> Option<&str> {
    let s = iso.trim();
    (s.len() >= 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-').then(|| &s[..10])
}

// ---------------------------------------------------------------- önemli anlar & ses izi

/// Önemli an: saniye + etiket.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Chapter {
    #[serde(alias = "t", alias = "start")]
    pub time: f64,
    #[serde(default, alias = "label", alias = "name")]
    pub title: String,
}

fn clean_chapters(mut c: Vec<Chapter>) -> Vec<Chapter> {
    c.retain(|x| x.time.is_finite() && x.time >= 0.0);
    c.sort_by(|a, b| a.time.total_cmp(&b.time));
    c.truncate(100);
    for x in &mut c {
        x.title = x.title.trim().chars().take(80).collect();
    }
    c
}

/// Varsayılan ses izi: `audioLang` / `audioTrack` (üstte ya da `behaviorHints` içinde).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioHint {
    audio_lang: Option<String>,
    audio_track: Option<u32>,
}

impl AudioHint {
    fn or(self, other: AudioHint) -> AudioHint {
        AudioHint {
            audio_lang: self.audio_lang.or(other.audio_lang),
            audio_track: self.audio_track.or(other.audio_track),
        }
    }

    /// mpv dosya seçeneği: iz numarası dilden önce gelir.
    fn opts(&self) -> Vec<(String, String)> {
        if let Some(n) = self.audio_track.filter(|n| *n > 0 && *n < 100) {
            return vec![("aid".into(), n.to_string())];
        }
        match self.audio_lang.as_deref().map(str::trim) {
            Some(l)
                if !l.is_empty()
                    && l.len() <= 16
                    && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
            {
                vec![("alang".into(), lang_aliases(&l.to_ascii_lowercase()))]
            }
            _ => Vec::new(),
        }
    }
}

/// Dosyalar dili kimi `en`, kimi `eng` diye işaretler: mpv'ye ikisi birden verilir.
fn lang_aliases(l: &str) -> String {
    const PAIRS: &[(&str, &[&str])] = &[
        ("en", &["eng"]),
        ("tr", &["tur"]),
        ("ru", &["rus"]),
        ("de", &["deu", "ger"]),
        ("fr", &["fra", "fre"]),
        ("es", &["spa"]),
        ("it", &["ita"]),
        ("pt", &["por"]),
        ("nl", &["nld", "dut"]),
        ("ar", &["ara"]),
        ("uk", &["ukr"]),
        ("pl", &["pol"]),
    ];
    for (two, three) in PAIRS {
        if l == *two || three.contains(&l) {
            let mut all = vec![l];
            all.extend(
                std::iter::once(*two)
                    .chain(three.iter().copied())
                    .filter(|x| *x != l),
            );
            return all.join(",");
        }
    }
    l.to_string()
}

// ---------------------------------------------------------------- kataloglar

/// Spor sekmesindeki bir katalog.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SportCatalog {
    pub addon: String,
    pub addon_name: String,
    pub kind: String,
    pub id: String,
    pub name: String,
    /// Manifestteki filtreler (`league`, `window`, `genre`, `season`, `search`, `skip`…).
    pub extra: Vec<Extra>,
}

struct LeagueDef {
    label_tr: &'static str,
    label_en: &'static str,
    source: LeagueSource,
}

#[derive(Clone, Copy)]
enum LeagueSource {
    Espn(&'static str, &'static str),
    EuroLeague(&'static str),
}

impl LeagueDef {
    fn label(&self) -> &'static str {
        if is_en() {
            self.label_en
        } else {
            self.label_tr
        }
    }

    fn matches_filter(&self, f: &str) -> bool {
        f.is_empty()
            || f.eq_ignore_ascii_case(self.label_tr)
            || f.eq_ignore_ascii_case(self.label_en)
    }
}

const FOOTBALL_LEAGUES: &[LeagueDef] = &[
    LeagueDef {
        label_tr: "Süper Lig",
        label_en: "Süper Lig",
        source: LeagueSource::Espn("soccer", "tur.1"),
    },
    LeagueDef {
        label_tr: "Şampiyonlar Ligi",
        label_en: "Champions League",
        source: LeagueSource::Espn("soccer", "uefa.champions"),
    },
    LeagueDef {
        label_tr: "Avrupa Ligi",
        label_en: "Europa League",
        source: LeagueSource::Espn("soccer", "uefa.europa"),
    },
    LeagueDef {
        label_tr: "Konferans Ligi",
        label_en: "Conference League",
        source: LeagueSource::Espn("soccer", "uefa.europa.conf"),
    },
    LeagueDef {
        label_tr: "Premier League",
        label_en: "Premier League",
        source: LeagueSource::Espn("soccer", "eng.1"),
    },
    LeagueDef {
        label_tr: "LaLiga",
        label_en: "LaLiga",
        source: LeagueSource::Espn("soccer", "esp.1"),
    },
    LeagueDef {
        label_tr: "Serie A",
        label_en: "Serie A",
        source: LeagueSource::Espn("soccer", "ita.1"),
    },
    LeagueDef {
        label_tr: "Bundesliga",
        label_en: "Bundesliga",
        source: LeagueSource::Espn("soccer", "ger.1"),
    },
    LeagueDef {
        label_tr: "Ligue 1",
        label_en: "Ligue 1",
        source: LeagueSource::Espn("soccer", "fra.1"),
    },
];

const BASKETBALL_LEAGUES: &[LeagueDef] = &[
    LeagueDef {
        label_tr: "EuroLeague",
        label_en: "EuroLeague",
        source: LeagueSource::EuroLeague("E"),
    },
    LeagueDef {
        label_tr: "EuroCup",
        label_en: "EuroCup",
        source: LeagueSource::EuroLeague("U"),
    },
    LeagueDef {
        label_tr: "NBA",
        label_en: "NBA",
        source: LeagueSource::Espn("basketball", "nba"),
    },
    LeagueDef {
        label_tr: "FIBA",
        label_en: "FIBA",
        source: LeagueSource::Espn("basketball", "fiba"),
    },
];

const MOTORSPORT_LEAGUES: &[LeagueDef] = &[
    LeagueDef {
        label_tr: "Formula 1",
        label_en: "Formula 1",
        source: LeagueSource::Espn("racing", "f1"),
    },
    LeagueDef {
        label_tr: "IndyCar",
        label_en: "IndyCar",
        source: LeagueSource::Espn("racing", "irl"),
    },
    LeagueDef {
        label_tr: "NASCAR",
        label_en: "NASCAR",
        source: LeagueSource::Espn("racing", "nascar-premier"),
    },
];

fn builtin_catalog_def(
    id: &str,
    tr_name: &'static str,
    en_name: &'static str,
    leagues: &[LeagueDef],
) -> SportCatalog {
    let windows = if is_en() {
        vec!["Current".into(), "Results".into(), "Upcoming".into()]
    } else {
        vec!["Güncel".into(), "Sonuçlar".into(), "Fikstür".into()]
    };
    SportCatalog {
        addon: BUILTIN.into(),
        addon_name: "KONİ".into(),
        kind: SPORTS.into(),
        id: id.into(),
        name: trs(tr_name, en_name).into(),
        extra: vec![
            Extra {
                name: "league".into(),
                options: leagues.iter().map(|l| l.label().to_string()).collect(),
                is_required: false,
            },
            Extra {
                name: "window".into(),
                options: windows,
                is_required: true,
            },
            Extra {
                name: "search".into(),
                options: Vec::new(),
                is_required: false,
            },
        ],
    }
}

pub fn catalogs(dir: &Path) -> Vec<SportCatalog> {
    let mut out = vec![
        builtin_catalog_def("football", "Futbol", "Football", FOOTBALL_LEAGUES),
        builtin_catalog_def("basketball", "Basketbol", "Basketball", BASKETBALL_LEAGUES),
        builtin_catalog_def(
            "motorsport",
            "Motor Sporları",
            "Motorsports",
            MOTORSPORT_LEAGUES,
        ),
    ];
    out.extend(addons(dir).into_iter().flat_map(|a| {
        a.catalogs
            .iter()
            .map(|c| SportCatalog {
                addon: a.url.clone(),
                addon_name: a.name.clone(),
                kind: c.kind.clone(),
                id: c.id.clone(),
                name: if c.name.trim().is_empty() {
                    c.id.clone()
                } else {
                    c.name.trim().to_string()
                },
                extra: c.extra.clone(),
            })
            .collect::<Vec<_>>()
    }));
    out
}

/// Motor sporları hafta sonu alt seansı (`Sıralama`, `Sprint`, `Yarış`…).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MatchSession {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// Katalogdaki maç/yarış kartı.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MatchCard {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub release_info: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Stremio `posterShape`: `poster` (2:3, varsayılan), `landscape`, `square`.
    #[serde(default)]
    pub poster_shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub league: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub league_logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// `"live"` | `"final"` | `"pre"`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away_team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away_logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<MatchSession>,
}

#[derive(Deserialize)]
struct Metas {
    #[serde(default)]
    metas: Vec<MatchCard>,
}

// ---------------------------------------------------------------- dahili fikstür çekici

/// Fikstür önbelleği: anahtar → (çekildiği an, kartlar).
type FeedCache = HashMap<String, (Instant, Vec<MatchCard>)>;

static FEED_CACHE: LazyLock<Mutex<FeedCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CARD_BY_ID: LazyLock<Mutex<HashMap<String, MatchCard>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn remember_cards(cards: &[MatchCard]) {
    let mut map = CARD_BY_ID.lock().unwrap();
    if map.len() > 4000 {
        map.clear();
    }
    for c in cards {
        map.insert(c.id.clone(), c.clone());
        for s in &c.sessions {
            if s.id != c.id {
                let mut sub = c.clone();
                sub.id = s.id.clone();
                sub.name = format!("{} · {}", c.name, s.name);
                if let Some(ref d) = s.date {
                    sub.date = Some(d.clone());
                }
                map.insert(sub.id.clone(), sub);
            }
        }
    }
}

fn known_card(id: &str) -> Option<MatchCard> {
    CARD_BY_ID.lock().unwrap().get(id).cloned()
}

fn clean_hex_color(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim().trim_start_matches('#');
    if s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()) && !s.eq_ignore_ascii_case("000000")
    {
        Some(format!("#{}", s.to_ascii_lowercase()))
    } else {
        None
    }
}

#[derive(Deserialize)]
struct EspnScoreboard {
    #[serde(default)]
    leagues: Vec<EspnLeague>,
    #[serde(default)]
    events: Vec<EspnEvent>,
}

#[derive(Deserialize)]
struct EspnLeague {
    #[serde(default)]
    logos: Vec<EspnLogo>,
}

#[derive(Deserialize)]
struct EspnLogo {
    #[serde(default)]
    href: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnEvent {
    #[serde(default)]
    date: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    season: Option<EspnSeason>,
    #[serde(default)]
    circuit: Option<EspnCircuit>,
    #[serde(default)]
    competitions: Vec<EspnComp>,
    #[serde(default)]
    status: Option<EspnStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnSeason {
    #[serde(default)]
    slug: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnCircuit {
    #[serde(default)]
    full_name: String,
    #[serde(default)]
    address: Option<EspnAddress>,
}

#[derive(Deserialize)]
struct EspnAddress {
    #[serde(default)]
    city: String,
    #[serde(default)]
    country: String,
}

#[derive(Deserialize)]
struct EspnComp {
    #[serde(default)]
    date: String,
    #[serde(rename = "type", default)]
    comp_type: Option<EspnCompType>,
    #[serde(default)]
    venue: Option<EspnVenue>,
    #[serde(default)]
    competitors: Vec<EspnCompetitor>,
    #[serde(default)]
    status: Option<EspnStatus>,
}

#[derive(Deserialize)]
struct EspnCompType {
    #[serde(default)]
    abbreviation: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnVenue {
    #[serde(default)]
    full_name: String,
    #[serde(default)]
    address: Option<EspnAddress>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnCompetitor {
    #[serde(default)]
    home_away: String,
    #[serde(default)]
    score: Option<serde_json::Value>,
    #[serde(default)]
    team: Option<EspnTeam>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnTeam {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    short_display_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    logo: String,
    /// Takım takvimi (`/teams/<id>/schedule`) yanıtında `logo` yerine `logos` gelir.
    #[serde(default)]
    logos: Vec<EspnLogo>,
    #[serde(default)]
    color: Option<String>,
}

impl EspnTeam {
    fn crest(&self) -> Option<String> {
        std::iter::once(self.logo.as_str())
            .chain(self.logos.iter().map(|l| l.href.as_str()))
            .find(|h| h.starts_with("https://"))
            .map(str::to_string)
    }
}

#[derive(Deserialize)]
struct EspnStatus {
    #[serde(rename = "type", default)]
    kind: Option<EspnStatusType>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnStatusType {
    #[serde(default)]
    state: String,
    #[serde(default)]
    short_detail: String,
}

fn score_str(v: &Option<serde_json::Value>) -> Option<String> {
    match v.as_ref()? {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Object(m) => m
            .get("displayValue")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn map_espn_status(st: Option<&EspnStatus>) -> (String, Option<String>) {
    let Some(k) = st.and_then(|s| s.kind.as_ref()) else {
        return ("pre".into(), None);
    };
    let state = match k.state.as_str() {
        "in" => "live",
        "post" => "final",
        _ => "pre",
    };
    let detail = (!k.short_detail.trim().is_empty()).then(|| k.short_detail.trim().to_string());
    (state.into(), detail)
}

fn session_code_and_label(abbr: &str, text: &str) -> (&'static str, &'static str) {
    let a = abbr.trim().to_ascii_lowercase();
    let t = text.trim().to_ascii_lowercase();
    if a == "race" || t.contains("race") {
        ("race", trs("Yarış", "Race"))
    } else if a.contains("sprint") && (a.contains("qual") || a.contains("shoot") || a == "sq") {
        (
            "sprint-qualifying",
            trs("Sprint Sıralama", "Sprint Qualifying"),
        )
    } else if a == "sprint" || t == "sprint" {
        ("sprint", "Sprint")
    } else if a.starts_with("qual") || t.contains("qualifying") {
        ("qualifying", trs("Sıralama", "Qualifying"))
    } else if a == "fp1" || t.contains("practice 1") {
        ("fp1", trs("1. Antrenman", "Practice 1"))
    } else if a == "fp2" || t.contains("practice 2") {
        ("fp2", trs("2. Antrenman", "Practice 2"))
    } else if a == "fp3" || t.contains("practice 3") {
        ("fp3", trs("3. Antrenman", "Practice 3"))
    } else {
        ("session", trs("Seans", "Session"))
    }
}

fn parse_espn_team_events(
    sb: EspnScoreboard,
    category: &str,
    league_label: &str,
) -> Vec<MatchCard> {
    let league_logo = sb
        .leagues
        .first()
        .and_then(|l| l.logos.first())
        .map(|l| l.href.clone())
        .filter(|h| h.starts_with("https://"));
    let mut out = Vec::new();
    for ev in sb.events {
        let Some(comp) = ev.competitions.first() else {
            continue;
        };
        let home_c = comp
            .competitors
            .iter()
            .find(|c| c.home_away == "home")
            .or_else(|| comp.competitors.first());
        let away_c = comp
            .competitors
            .iter()
            .find(|c| c.home_away == "away")
            .or_else(|| comp.competitors.get(1));
        let (Some(hc), Some(ac)) = (home_c, away_c) else {
            continue;
        };
        let (Some(ht), Some(at)) = (hc.team.as_ref(), ac.team.as_ref()) else {
            continue;
        };
        let home_name = [&ht.display_name, &ht.short_display_name, &ht.name]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_default();
        let away_name = [&at.display_name, &at.short_display_name, &at.name]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_default();
        if home_name.is_empty() || away_name.is_empty() {
            continue;
        }
        let date_raw = if !comp.date.is_empty() {
            &comp.date
        } else {
            &ev.date
        };
        let Some(ymd) = iso_ymd(date_raw) else {
            continue;
        };
        let id = build_team_match_id(category, ymd, &home_name, &away_name);
        if !valid_id(&id) {
            continue;
        }
        let (status, status_text) = map_espn_status(comp.status.as_ref().or(ev.status.as_ref()));
        let score = if status != "pre" {
            match (score_str(&hc.score), score_str(&ac.score)) {
                (Some(hs), Some(as_)) => Some(format!("{hs} - {as_}")),
                _ => None,
            }
        } else {
            None
        };
        let venue = comp.venue.as_ref().and_then(|v| {
            let mut parts = Vec::new();
            if !v.full_name.trim().is_empty() {
                parts.push(v.full_name.trim().to_string());
            }
            if let Some(addr) = &v.address {
                if !addr.city.trim().is_empty() {
                    parts.push(addr.city.trim().to_string());
                }
            }
            (!parts.is_empty()).then(|| parts.join(", "))
        });
        let stage = ev
            .season
            .as_ref()
            .map(|s| s.slug.replace('-', " "))
            .filter(|s| !s.trim().is_empty() && s != "regular season");
        let desc_parts: Vec<String> = [
            Some(league_label.to_string()),
            stage.clone(),
            venue.clone(),
            Some(ymd.to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        out.push(MatchCard {
            id,
            kind: SPORTS.into(),
            name: format!("{home_name} vs {away_name}"),
            poster: None,
            release_info: Some(format!("{league_label} · {ymd}")),
            description: Some(desc_parts.join(" • ")),
            poster_shape: None,
            category: Some(category.into()),
            league: Some(league_label.into()),
            league_logo: league_logo.clone(),
            date: Some(date_raw.clone()),
            status: Some(status),
            status_text,
            venue,
            stage,
            home_team: Some(home_name),
            away_team: Some(away_name),
            home_logo: ht.crest(),
            away_logo: at.crest(),
            home_color: clean_hex_color(ht.color.as_deref()),
            away_color: clean_hex_color(at.color.as_deref()),
            score,
            sessions: Vec::new(),
        });
    }
    out
}

fn parse_espn_motorsport_events(sb: EspnScoreboard, league_label: &str) -> Vec<MatchCard> {
    let league_logo = sb
        .leagues
        .first()
        .and_then(|l| l.logos.first())
        .map(|l| l.href.clone())
        .filter(|h| h.starts_with("https://"));
    let mut out = Vec::new();
    for (idx, ev) in sb.events.into_iter().enumerate() {
        if ev.name.trim().is_empty() {
            continue;
        }
        let race_comp = ev
            .competitions
            .iter()
            .find(|c| {
                c.comp_type
                    .as_ref()
                    .is_some_and(|t| t.abbreviation.eq_ignore_ascii_case("race"))
            })
            .or_else(|| ev.competitions.last());
        let main_date = race_comp
            .map(|c| c.date.as_str())
            .filter(|d| !d.is_empty())
            .unwrap_or(&ev.date);
        let Some(race_ymd) = iso_ymd(main_date) else {
            continue;
        };
        let id = build_motorsport_id(race_ymd, &ev.name, None);
        if !valid_id(&id) {
            continue;
        }
        let mut sessions = Vec::new();
        if ev.competitions.len() > 1 {
            for c in &ev.competitions {
                let (abbr, txt) = c
                    .comp_type
                    .as_ref()
                    .map(|t| (t.abbreviation.as_str(), t.text.as_str()))
                    .unwrap_or(("", ""));
                let (code, label) = session_code_and_label(abbr, txt);
                if code == "session" {
                    continue;
                }
                let s_ymd = iso_ymd(&c.date).unwrap_or(race_ymd);
                let sid = if code == "race" {
                    id.clone()
                } else {
                    build_motorsport_id(s_ymd, &ev.name, Some(code))
                };
                if valid_id(&sid) && !sessions.iter().any(|x: &MatchSession| x.id == sid) {
                    sessions.push(MatchSession {
                        id: sid,
                        name: label.to_string(),
                        date: (!c.date.is_empty()).then(|| c.date.clone()),
                    });
                }
            }
        }
        let (status, status_text) = map_espn_status(
            race_comp
                .and_then(|c| c.status.as_ref())
                .or(ev.status.as_ref()),
        );
        let venue = ev.circuit.as_ref().and_then(|c| {
            let mut parts = Vec::new();
            if !c.full_name.trim().is_empty() {
                parts.push(c.full_name.trim().to_string());
            }
            if let Some(addr) = &c.address {
                if !addr.city.trim().is_empty() {
                    parts.push(addr.city.trim().to_string());
                }
                if !addr.country.trim().is_empty() {
                    parts.push(addr.country.trim().to_string());
                }
            }
            (!parts.is_empty()).then(|| parts.join(", "))
        });
        let stage = Some(format!("Round {:02}", idx + 1));
        let clean_title = clean_gp_display_name(&ev.name);
        let desc_parts: Vec<String> = [
            Some(league_label.to_string()),
            stage.clone(),
            venue.clone(),
            Some(race_ymd.to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        out.push(MatchCard {
            id,
            kind: SPORTS.into(),
            name: clean_title,
            poster: None,
            release_info: Some(format!("{league_label} · {race_ymd}")),
            description: Some(desc_parts.join(" • ")),
            poster_shape: None,
            category: Some("motorsport".into()),
            league: Some(league_label.into()),
            league_logo: league_logo.clone(),
            date: Some(main_date.to_string()),
            status: Some(status),
            status_text,
            venue,
            stage,
            home_team: None,
            away_team: None,
            home_logo: league_logo.clone(),
            away_logo: None,
            home_color: Some("#e10600".into()),
            away_color: Some("#1f2937".into()),
            score: None,
            sessions,
        });
    }
    out
}

/// `"Etihad Airways Abu Dhabi Grand Prix"` → `"Abu Dhabi Grand Prix"`.
fn clean_gp_display_name(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let gp_idx = words
        .windows(2)
        .position(|w| w[0].eq_ignore_ascii_case("grand") && w[1].eq_ignore_ascii_case("prix"));
    let Some(gp_pos) = gp_idx else {
        return raw.trim().to_string();
    };
    let lower: Vec<String> = words
        .iter()
        .map(|w| fold_ascii(w).trim().to_string())
        .collect();
    let mut start = 0;
    loop {
        let rem = gp_pos.saturating_sub(start);
        if rem <= 1 {
            break;
        }
        if lower[start] == "crypto.com" || lower[start] == "crypto com" {
            start += 1;
            continue;
        }
        if let Some(p) = GP_MULTI_SPONSORS.iter().find(|p| {
            rem > p.len()
                && lower[start..start + p.len()]
                    .iter()
                    .map(String::as_str)
                    .eq(p.iter().copied())
        }) {
            start += p.len();
            continue;
        }
        if GP_SINGLE_SPONSORS.contains(&lower[start].as_str()) {
            start += 1;
            continue;
        }
        break;
    }
    words[start..].join(" ")
}

#[derive(Deserialize)]
struct EuroLeagueResp {
    #[serde(default)]
    data: Vec<EuroLeagueGame>,
}

#[derive(Deserialize)]
struct EuroLeagueGame {
    #[serde(default)]
    date: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    round: Option<EuroLeagueRound>,
    #[serde(default)]
    venue: Option<EuroLeagueVenue>,
    #[serde(default)]
    home: Option<EuroLeagueClub>,
    #[serde(default)]
    away: Option<EuroLeagueClub>,
}

#[derive(Deserialize)]
struct EuroLeagueRound {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct EuroLeagueVenue {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EuroLeagueClub {
    #[serde(default)]
    name: String,
    #[serde(default)]
    score: Option<i64>,
    #[serde(default)]
    image_urls: Option<EuroLeagueImages>,
}

#[derive(Deserialize)]
struct EuroLeagueImages {
    #[serde(default)]
    crest: String,
}

fn parse_euroleague_games(resp: EuroLeagueResp, league_label: &str) -> Vec<MatchCard> {
    let mut out = Vec::new();
    for g in resp.data {
        let (Some(h), Some(a)) = (g.home.as_ref(), g.away.as_ref()) else {
            continue;
        };
        let (hn, an) = (h.name.trim(), a.name.trim());
        if hn.is_empty() || an.is_empty() {
            continue;
        }
        let Some(ymd) = iso_ymd(&g.date) else {
            continue;
        };
        let id = build_team_match_id("basketball", ymd, hn, an);
        if !valid_id(&id) {
            continue;
        }
        let st_low = g.status.to_ascii_lowercase();
        let status = if st_low == "live" {
            "live"
        } else if st_low == "result" || st_low == "played" {
            "final"
        } else {
            "pre"
        };
        let score = if status != "pre" {
            match (h.score, a.score) {
                (Some(hs), Some(as_)) if hs > 0 || as_ > 0 || status == "final" => {
                    Some(format!("{hs} - {as_}"))
                }
                _ => None,
            }
        } else {
            None
        };
        let stage = g
            .round
            .as_ref()
            .map(|r| r.name.trim().to_string())
            .filter(|s| !s.is_empty());
        let venue = g
            .venue
            .as_ref()
            .map(|v| v.name.trim().to_string())
            .filter(|s| !s.is_empty());
        let desc_parts: Vec<String> = [
            Some(league_label.to_string()),
            stage.clone(),
            venue.clone(),
            Some(ymd.to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let crest = |c: &EuroLeagueClub| {
            c.image_urls
                .as_ref()
                .map(|i| i.crest.trim().to_string())
                .filter(|u| u.starts_with("https://"))
        };
        out.push(MatchCard {
            id,
            kind: SPORTS.into(),
            name: format!("{hn} vs {an}"),
            poster: None,
            release_info: Some(format!("{league_label} · {ymd}")),
            description: Some(desc_parts.join(" • ")),
            poster_shape: None,
            category: Some("basketball".into()),
            league: Some(league_label.into()),
            league_logo: None,
            date: Some(g.date),
            status: Some(status.into()),
            status_text: None,
            venue,
            stage,
            home_team: Some(hn.into()),
            away_team: Some(an.into()),
            home_logo: crest(h),
            away_logo: crest(a),
            home_color: Some("#ff7a00".into()),
            away_color: Some("#1e3a8a".into()),
            score,
            sessions: Vec::new(),
        });
    }
    out
}

fn feed_url(src: LeagueSource, period: &str) -> String {
    match src {
        LeagueSource::Espn(sport, slug) => {
            // Varsayılan sayfa 100 maç; bir yıllık sezon isteği için üst sınır yükseltilir.
            format!("{ESPN_BASE}/{sport}/{slug}/scoreboard?dates={period}&limit=1000")
        }
        LeagueSource::EuroLeague(comp) => {
            format!("{EUROLEAGUE_BASE}/competitions/{comp}/seasons/{comp}{period}/games?limit=500")
        }
    }
}

/// ESPN scoreboard / takım takvimi ya da EuroLeague fikstürü; 10 dk önbellekli.
async fn fetch_cached_feed(
    cache_key: String,
    category: &'static str,
    label: &'static str,
    src: LeagueSource,
    url: String,
) -> Result<Vec<MatchCard>, String> {
    if let Some((at, list)) = FEED_CACHE.lock().unwrap().get(&cache_key) {
        if at.elapsed() < FEED_TTL {
            return Ok(list.clone());
        }
    }
    let cards = match src {
        LeagueSource::Espn(sport, _) => {
            let sb: EspnScoreboard = get_json(&url).await?;
            if sport == "racing" {
                parse_espn_motorsport_events(sb, label)
            } else {
                parse_espn_team_events(sb, category, label)
            }
        }
        LeagueSource::EuroLeague(_) => {
            let resp: EuroLeagueResp = get_json(&url).await?;
            parse_euroleague_games(resp, label)
        }
    };
    remember_cards(&cards);
    FEED_CACHE
        .lock()
        .unwrap()
        .insert(cache_key, (Instant::now(), cards.clone()));
    Ok(cards)
}

#[derive(Deserialize)]
struct EspnTeamsResp {
    #[serde(default)]
    sports: Vec<EspnTeamsSport>,
}

#[derive(Deserialize)]
struct EspnTeamsSport {
    #[serde(default)]
    leagues: Vec<EspnTeamsLeague>,
}

#[derive(Deserialize)]
struct EspnTeamsLeague {
    #[serde(default)]
    teams: Vec<EspnTeamWrap>,
}

#[derive(Deserialize)]
struct EspnTeamWrap {
    team: EspnTeamEntry,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EspnTeamEntry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    short_display_name: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    name: String,
}

const TEAMS_TTL: Duration = Duration::from_secs(12 * 3600);

/// Ligin takım listesi: (ESPN takım kimliği, aranacak sadeleştirilmiş adlar).
type TeamList = Vec<(String, String)>;

static TEAMS_CACHE: LazyLock<Mutex<HashMap<String, (Instant, TeamList)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

async fn espn_teams(sport: &str, slug: &str) -> TeamList {
    let url = format!("{ESPN_BASE}/{sport}/{slug}/teams");
    if let Some((at, list)) = TEAMS_CACHE.lock().unwrap().get(&url) {
        if at.elapsed() < TEAMS_TTL {
            return list.clone();
        }
    }
    let Ok(resp) = get_json::<EspnTeamsResp>(&url).await else {
        return Vec::new();
    };
    let list: TeamList = resp
        .sports
        .into_iter()
        .flat_map(|s| s.leagues)
        .flat_map(|l| l.teams)
        .map(|w| w.team)
        .filter(|t| !t.id.is_empty() && t.id.bytes().all(|b| b.is_ascii_digit()))
        .map(|t| {
            let hay = fold_ascii(&format!(
                "{} {} {} {}",
                t.display_name, t.short_display_name, t.location, t.name
            ));
            (t.id, hay)
        })
        .collect();
    TEAMS_CACHE
        .lock()
        .unwrap()
        .insert(url, (Instant::now(), list.clone()));
    list
}

/// `from`..=`to` (UTC gün sayısı) aralığının kapsadığı aylar.
fn months_between(from: i64, to: i64) -> Vec<(i32, u32)> {
    let (fy, fm, _) = civil_from_days(from);
    let (ty, tm, _) = civil_from_days(to);
    let mut out = vec![(fy, fm)];
    while *out.last().unwrap() < (ty, tm) {
        let (y, m) = *out.last().unwrap();
        out.push(shift_ym(y, m, 1));
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowMode {
    Current,
    Results,
    Upcoming,
}

impl WindowMode {
    fn parse(s: &str) -> Self {
        let low = s.trim().to_ascii_lowercase();
        if low.starts_with("sonu") || low == "results" {
            Self::Results
        } else if low.starts_with("fikst") || low == "upcoming" {
            Self::Upcoming
        } else {
            Self::Current
        }
    }
}

/// Varsayılan pencere: bugünden 30 gün geri, 7 gün ileri.
const PAST_DAYS: i64 = 30;
const AHEAD_DAYS: i64 = 7;

async fn fetch_category_cards(
    cat_id: &str,
    league_filter: &str,
    win: WindowMode,
    search: &str,
) -> Result<Vec<MatchCard>, String> {
    let (category, leagues): (&'static str, &[LeagueDef]) = match cat_id {
        "football" => ("football", FOOTBALL_LEAGUES),
        "basketball" => ("basketball", BASKETBALL_LEAGUES),
        "motorsport" => ("motorsport", MOTORSPORT_LEAGUES),
        _ => return Err(trs("katalog bulunamadı", "catalog not found").into()),
    };

    let now = now_epoch_secs();
    let today = now.div_euclid(86_400);
    let (year, month, _) = civil_from_days(today);
    let q = fold_ascii(search);
    let q_toks: Vec<&str> = q.split_whitespace().collect();
    let has_search = !q_toks.is_empty();
    // Kısa sorgularda (ör. "fc") takım/lig taraması yapılmaz; yalnız güncel kartlar süzülür.
    let deep_search = q.chars().filter(|c| !c.is_whitespace()).count() >= 3;
    let leagues: Vec<&LeagueDef> = leagues
        .iter()
        .filter(|l| l.matches_filter(league_filter))
        .collect();
    let mut calls = Vec::new();

    // ESPN tarih aralığı (`dates=YYYYMMDD-YYYYMMDD`) istekleri 400 döndüğü için aralık
    // ay ay (`dates=YYYYMM`) çekilir; pencere dışı maçlar sonra tarihle süzülür.
    let (from, to) = match win {
        WindowMode::Current => (today - PAST_DAYS, today + AHEAD_DAYS),
        WindowMode::Results => (today - PAST_DAYS, today),
        WindowMode::Upcoming => (today - 1, today + 30),
    };
    let from = if has_search {
        from.min(today - PAST_DAYS)
    } else {
        from
    };

    for l in &leagues {
        let label = l.label();
        match l.source {
            LeagueSource::Espn("racing", _) => {
                let mut years = vec![year];
                if (win == WindowMode::Results || has_search) && month <= 3 {
                    years.push(year - 1);
                }
                if win == WindowMode::Upcoming && month >= 11 {
                    years.push(year + 1);
                }
                for y in years {
                    let p = y.to_string();
                    let key = format!("espn:{category}:{label}:{p}");
                    calls.push(fetch_cached_feed(
                        key,
                        category,
                        label,
                        l.source,
                        feed_url(l.source, &p),
                    ));
                }
            }
            LeagueSource::Espn(_, _) => {
                let mut periods: Vec<String> = months_between(from, to)
                    .into_iter()
                    .map(|(y, m)| ym_str(y, m))
                    .collect();
                // Lig adıyla aramada ligin bütün sezonu (iki takvim yılı) çekilir.
                let league_hit = deep_search
                    && [l.label_tr, l.label_en]
                        .iter()
                        .any(|n| q_toks.iter().all(|t| fold_ascii(n).contains(t)));
                if league_hit {
                    let other = if month >= 7 { year + 1 } else { year - 1 };
                    periods = vec![year.to_string(), other.to_string()];
                }
                for p in periods {
                    let key = format!("espn:{category}:{label}:{p}");
                    calls.push(fetch_cached_feed(
                        key,
                        category,
                        label,
                        l.source,
                        feed_url(l.source, &p),
                    ));
                }
            }
            LeagueSource::EuroLeague(comp) => {
                let season_year = if month >= 8 { year } else { year - 1 };
                let p = season_year.to_string();
                let key = format!("el:{comp}:{p}");
                calls.push(fetch_cached_feed(
                    key,
                    category,
                    label,
                    l.source,
                    feed_url(l.source, &p),
                ));
            }
        }
    }

    // Takım adıyla aramada takımın sezon takvimi (oynanmış maçlar + futbolda kalan fikstür).
    if deep_search {
        let espn: Vec<(&LeagueDef, &'static str, &'static str)> = leagues
            .iter()
            .filter_map(|l| match l.source {
                LeagueSource::Espn(sport, slug) if sport != "racing" => Some((*l, sport, slug)),
                _ => None,
            })
            .collect();
        let lists = futures_util::future::join_all(
            espn.iter().map(|(_, sport, slug)| espn_teams(sport, slug)),
        )
        .await;
        let mut picked = 0;
        for ((l, sport, slug), teams) in espn.iter().zip(lists) {
            for (tid, hay) in teams {
                if picked >= 8 || !q_toks.iter().all(|t| hay.contains(t)) {
                    continue;
                }
                picked += 1;
                let base = format!("{ESPN_BASE}/{sport}/{slug}/teams/{tid}/schedule");
                let mut urls = vec![base.clone()];
                if *sport == "soccer" {
                    urls.push(format!("{base}?fixture=true"));
                }
                for u in urls {
                    calls.push(fetch_cached_feed(
                        format!("espn:{u}"),
                        category,
                        l.label(),
                        l.source,
                        u,
                    ));
                }
            }
        }
    }

    let results = futures_util::future::join_all(calls).await;
    let mut all = Vec::new();
    let mut last_err = None;
    let mut any_ok = false;
    for res in results {
        match res {
            Ok(cards) => {
                any_ok = true;
                for c in cards {
                    if !all.iter().any(|x: &MatchCard| x.id == c.id) {
                        all.push(c);
                    }
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    if !any_ok {
        if let Some(e) = last_err {
            return Err(tr!("fikstür alınamadı: {e}", "couldn't load fixtures: {e}"));
        }
    }
    Ok(all)
}

/// Canlı maçlar en üstte; sonra önümüzdeki 7 gün dahil en yeniden eskiye;
/// daha ileri tarihli fikstür (sezon aramasında) en sonda, yakından uzağa.
fn recent_first_key(c: &MatchCard, now: i64) -> (i64, i64) {
    let t = c.date.as_deref().and_then(parse_iso_secs).unwrap_or(now);
    if c.status.as_deref() == Some("live") {
        (0, -t)
    } else if t <= now + AHEAD_DAYS * 86_400 {
        (1, -t)
    } else {
        (2, t)
    }
}

fn filter_and_sort_builtin(cards: Vec<MatchCard>, win: WindowMode, search: &str) -> Vec<MatchCard> {
    let now = now_epoch_secs();
    let q = fold_ascii(search);
    let q_toks: Vec<&str> = q.split_whitespace().collect();

    if !q_toks.is_empty() {
        let mut matched: Vec<MatchCard> = cards
            .into_iter()
            .filter(|c| {
                let hay = fold_ascii(&format!(
                    "{} {} {} {}",
                    c.name,
                    c.league.as_deref().unwrap_or_default(),
                    c.venue.as_deref().unwrap_or_default(),
                    c.id
                ));
                q_toks.iter().all(|t| hay.contains(t))
            })
            .collect();
        matched.sort_by_key(|c| recent_first_key(c, now));
        matched.truncate(600);
        return matched;
    }

    let past_horizon = PAST_DAYS * 86_400;
    let future_horizon = AHEAD_DAYS * 86_400;

    let mut filtered: Vec<MatchCard> = cards
        .iter()
        .filter(|c| {
            let st = c.status.as_deref().unwrap_or("pre");
            let t = c.date.as_deref().and_then(parse_iso_secs).unwrap_or(now);
            match win {
                WindowMode::Current => {
                    st == "live" || (t >= now - past_horizon && t <= now + future_horizon)
                }
                WindowMode::Results => st == "final" || (st != "live" && t < now - 3 * 3600),
                WindowMode::Upcoming => st == "live" || (st == "pre" && t >= now - 6 * 3600),
            }
        })
        .cloned()
        .collect();

    // Sezon dışı (ör. yazın ya da kış arasında) dar pencerede maç yoksa en yakın maçları göster.
    if filtered.is_empty() && win == WindowMode::Current && !cards.is_empty() {
        filtered = cards;
    }

    filtered.sort_by_key(|c| {
        let st = c.status.as_deref().unwrap_or("pre");
        let t = c.date.as_deref().and_then(parse_iso_secs).unwrap_or(now);
        match win {
            WindowMode::Current => recent_first_key(c, now),
            WindowMode::Results => (1, -t),
            WindowMode::Upcoming => (i64::from(st != "live"), t),
        }
    });
    filtered.truncate(600);
    filtered
}

/// Stremio katalog adresi: filtre varsa `…/catalog/<tip>/<id>/ad=değer&ad=değer.json`.
/// Yalnız katalogun bildirdiği, boş olmayan filtreler eklenir.
fn catalog_url(base: &str, c: &crate::addons::Catalog, extra: &[(String, String)]) -> String {
    let parts: Vec<String> = c
        .extra
        .iter()
        .filter_map(|e| {
            let v = extra.iter().find(|(k, _)| *k == e.name)?.1.trim();
            (!v.is_empty()).then(|| format!("{}={}", enc(&e.name), enc(v)))
        })
        .collect();
    let tail = if parts.is_empty() {
        String::new()
    } else {
        format!("/{}", parts.join("&"))
    };
    format!("{base}/catalog/{}/{}{tail}.json", seg(&c.kind), seg(&c.id))
}

/// `encodeURIComponent` gibi (filtre değerleri için; `:` de kodlanır).
fn enc(s: &str) -> String {
    seg(s).replace(':', "%3A")
}

/// Arama: kurulu spor addon'larının `search` filtresi bildiren kataloglarına
/// standart `…/catalog/<tip>/<id>/search=<sorgu>.json` isteği.
async fn addon_search(dir: &Path, query: &str) -> Vec<MatchCard> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let extra = [("search".to_string(), q.to_string())];
    let urls: Vec<String> = addons(dir)
        .iter()
        .flat_map(|a| {
            a.catalogs
                .iter()
                .filter(|c| c.extra.iter().any(|e| e.name == "search"))
                .map(|c| catalog_url(a.base(), c, &extra))
                .collect::<Vec<_>>()
        })
        .collect();
    let results = futures_util::future::join_all(urls.iter().map(|u| get_json::<Metas>(u))).await;
    let mut out: Vec<MatchCard> = Vec::new();
    for m in results.into_iter().flatten() {
        for c in m.metas {
            if valid_kind(&c.kind) && valid_id(&c.id) && !out.iter().any(|x| x.id == c.id) {
                out.push(c);
            }
        }
    }
    out.truncate(300);
    out
}

pub async fn catalog(
    dir: &Path,
    addon: &str,
    kind: &str,
    id: &str,
    extra: &[(String, String)],
) -> Result<Vec<MatchCard>, String> {
    if addon == BUILTIN {
        let find_param = |name: &str| {
            extra
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.trim())
                .unwrap_or_default()
        };
        let league = find_param("league");
        let win = WindowMode::parse(find_param("window"));
        let search = find_param("search");
        if id == "all" {
            let (fb, bb, ms, from_addons) = futures_util::future::join4(
                fetch_category_cards("football", "", win, search),
                fetch_category_cards("basketball", "", win, search),
                fetch_category_cards("motorsport", "", win, search),
                addon_search(dir, search),
            )
            .await;
            let mut combined = Vec::new();
            for list in [fb, bb, ms].into_iter().flatten() {
                combined.extend(list);
            }
            let mut out = filter_and_sort_builtin(combined, win, search);
            for c in from_addons {
                if !out.iter().any(|x| x.id == c.id) {
                    out.push(c);
                }
            }
            return Ok(out);
        }
        let raw = fetch_category_cards(id, league, win, search).await?;
        return Ok(filter_and_sort_builtin(raw, win, search));
    }

    let a = addons(dir)
        .into_iter()
        .find(|a| a.url == addon)
        .ok_or_else(|| trs("addon bulunamadı", "addon not found").to_string())?;
    let c = a
        .catalogs
        .iter()
        .find(|c| c.kind == kind && c.id == id)
        .ok_or_else(|| trs("katalog bulunamadı", "catalog not found").to_string())?;
    let url = catalog_url(a.base(), c, extra);
    let m: Metas = get_json(&url).await?;
    Ok(m.metas
        .into_iter()
        .filter(|c| valid_kind(&c.kind) && valid_id(&c.id))
        .take(500)
        .collect())
}

// ---------------------------------------------------------------- künye + kaynaklar

/// Maç künyesi (`/meta`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MatchMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub release_info: Option<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default, skip_serializing)]
    audio_lang: Option<String>,
    #[serde(default, skip_serializing)]
    audio_track: Option<u32>,
}

#[derive(Deserialize)]
struct MetaResp {
    meta: Option<MatchMeta>,
}

/// İlk yanıt veren addon'un künyesi; yoksa dahili fikstür kartından özet künye.
pub async fn meta(list: &[Addon], kind: &str, id: &str) -> Option<MatchMeta> {
    let calls = list.iter().filter(|a| offers(a, "meta")).map(|a| {
        let url = format!("{}/meta/{}/{}.json", a.base(), seg(kind), seg(id));
        async move { get_json::<MetaResp>(&url).await }
    });
    let ext = futures_util::future::join_all(calls)
        .await
        .into_iter()
        .find_map(|r| r.ok().and_then(|m| m.meta))
        .map(|mut m| {
            m.chapters = clean_chapters(m.chapters);
            m
        });
    if ext.is_some() {
        return ext;
    }
    known_card(id).map(|c| MatchMeta {
        id: c.id,
        name: c.name,
        poster: c.poster,
        background: None,
        description: c.description,
        release_info: c.release_info,
        chapters: Vec::new(),
        audio_lang: None,
        audio_track: None,
    })
}

#[derive(Deserialize)]
struct Streams {
    #[serde(default)]
    streams: Vec<RawStream>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStream {
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    url: Option<String>,
    info_hash: Option<String>,
    #[serde(default)]
    chapters: Vec<Chapter>,
    #[serde(flatten)]
    audio: AudioHint,
    #[serde(default)]
    behavior_hints: Option<AudioHint>,
}

/// Oynatılabilir kaynak (yalnız doğrudan http/https).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SportStream {
    pub addon: String,
    pub name: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_lang: Option<String>,
    pub chapters: Vec<Chapter>,
    #[serde(skip)]
    audio: AudioHint,
}

impl RawStream {
    fn into_stream(self, addon: &str) -> Option<SportStream> {
        if self.info_hash.is_some() {
            return None;
        }
        let url = self.url?.trim().to_string();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return None;
        }
        let title = if self.title.is_empty() {
            self.description
        } else {
            self.title
        };
        let audio = self.audio.or(self.behavior_hints.unwrap_or_default());
        let audio_lang = audio
            .audio_lang
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 16)
            .map(str::to_ascii_lowercase);
        Some(SportStream {
            addon: addon.to_string(),
            name: self.name,
            title,
            url,
            audio_lang,
            chapters: clean_chapters(self.chapters),
            audio,
        })
    }
}

fn stream_quality_score(s: &SportStream) -> (i32, i32) {
    let all = format!("{}\n{}", s.name, s.title).to_ascii_lowercase();
    let res = if all.contains("2160p") || all.contains("4k") || all.contains("uhd") {
        4
    } else if all.contains("1440p") || all.contains("2k") {
        3
    } else if all.contains("1080p") || all.contains("1080i") || all.contains("fhd") {
        2
    } else if all.contains("720p") {
        1
    } else {
        0
    };
    let fps = i32::from(all.contains("50fps") || all.contains("60fps"));
    (res, fps)
}

#[derive(Clone, Serialize)]
pub struct StreamList {
    pub streams: Vec<SportStream>,
    /// Yanıt vermeyen addon'lar ("ad: hata").
    pub errors: Vec<String>,
}

type MatchCacheEntry = (Instant, String, Option<MatchMeta>, StreamList);
static MATCH_CACHE: LazyLock<Mutex<HashMap<String, MatchCacheEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn addon_sig(list: &[Addon]) -> String {
    list.iter()
        .map(|a| a.url.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

pub async fn streams(list: &[Addon], kind: &str, id: &str) -> StreamList {
    let calls = list.iter().filter(|a| offers(a, "stream")).map(|a| {
        let url = format!("{}/stream/{}/{}.json", a.base(), seg(kind), seg(id));
        async move { (a, get_json::<Streams>(&url).await) }
    });
    let mut out = StreamList {
        streams: Vec::new(),
        errors: Vec::new(),
    };
    for (a, res) in futures_util::future::join_all(calls).await {
        match res {
            Ok(s) => out
                .streams
                .extend(s.streams.into_iter().filter_map(|r| r.into_stream(&a.name))),
            Err(e) => out.errors.push(format!("{}: {e}", a.name)),
        }
    }
    out.streams
        .sort_by_key(|a| std::cmp::Reverse(stream_quality_score(a)));
    out
}

/// Künye ve kaynakları paralel çekip kısa süreli önbelleğe yazar (`sport_open` yeniden sormasın).
pub async fn fetch_match(list: &[Addon], kind: &str, id: &str) -> (Option<MatchMeta>, StreamList) {
    let sig = addon_sig(list);
    let key = format!("{kind}|{id}");
    if let Some((at, old_sig, m, s)) = MATCH_CACHE.lock().unwrap().get(&key) {
        if *old_sig == sig && at.elapsed() < MATCH_TTL && !s.streams.is_empty() {
            return (m.clone(), s.clone());
        }
    }
    let (m, s) = futures_util::future::join(meta(list, kind, id), streams(list, kind, id)).await;
    if !s.streams.is_empty() {
        let mut cache = MATCH_CACHE.lock().unwrap();
        if cache.len() > 200 {
            cache.clear();
        }
        cache.insert(key, (Instant::now(), sig, m.clone(), s.clone()));
    }
    (m, s)
}

// ---------------------------------------------------------------- açma

/// Açanın listeden seçtiği kaynak (maç kimliği → adres): odada da kendisi bunu açar,
/// diğerleri kendi addon'larının en yüksek kaliteli kaynağını.
static PREFERRED: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn prefer(id: &str, url: &str) {
    *PREFERRED.lock().unwrap() = Some((id.to_string(), url.to_string()));
}

/// Yüklenen maçın önemli anları (UI `sport_chapters` ile okur).
static CHAPTERS: Mutex<Option<(String, Vec<Chapter>)>> = Mutex::new(None);

#[derive(Serialize, Clone)]
struct ChaptersEvent<'a> {
    src: &'a str,
    chapters: &'a [Chapter],
}

pub fn chapters_for(id: &str) -> Vec<Chapter> {
    match CHAPTERS.lock().unwrap().as_ref() {
        Some((k, c)) if k == id => c.clone(),
        _ => Vec::new(),
    }
}

fn dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

/// Maçı bu bilgisayarın addon'larıyla çözer: seçilen (yoksa en iyi) doğrudan akış, künyedeki
/// ses izi ve önemli anlar. Yüklemez.
pub async fn resolve(
    app: &tauri::AppHandle,
    kind: &str,
    id: &str,
    title: &str,
) -> Result<crate::media::Stream, String> {
    if !valid_kind(kind) || !valid_id(id) {
        return Err(trs("geçersiz maç", "invalid match").into());
    }
    let list = addons(&dir(app)?);
    if list.is_empty() {
        return Err(trs(
            "Spor yayınları için önce Sağlayıcı & addon'lar sayfasından spor addon'unu ekle",
            "Add your sports addon in Provider & addons first to play matches",
        )
        .into());
    }
    let (meta, found) = fetch_match(&list, kind, id).await;
    let want = PREFERRED
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(k, _)| k == id)
        .map(|(_, u)| u.clone());
    let mut all = found.streams;
    let pick = want
        .and_then(|u| all.iter().position(|s| s.url == u))
        .unwrap_or(0);
    if all.is_empty() {
        return Err(if found.errors.is_empty() {
            trs(
                "Bu maç için oynatılabilir kaynak yok",
                "No playable source for this match",
            )
            .to_string()
        } else {
            found.errors.join(" · ")
        });
    }
    let s = all.remove(pick);
    let meta = meta.unwrap_or_default();
    let audio = s.audio.clone().or(AudioHint {
        audio_lang: meta.audio_lang.clone(),
        audio_track: meta.audio_track,
    });
    let chapters = if s.chapters.is_empty() {
        meta.chapters.clone()
    } else {
        s.chapters.clone()
    };
    let name = if !title.is_empty() && title != id {
        title.to_string()
    } else if !meta.name.is_empty() {
        meta.name.clone()
    } else {
        id.to_string()
    };
    let _ = app.emit(
        "sport://chapters",
        ChaptersEvent {
            src: id,
            chapters: &chapters,
        },
    );
    *CHAPTERS.lock().unwrap() = Some((id.to_string(), chapters));
    Ok(crate::media::Stream {
        opts: audio.opts(),
        ..crate::media::Stream::plain(s.url, None, name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_kinds() {
        assert!(valid_id("ucl-1617-qf2-rma-bay"));
        assert!(valid_id("sport:123"));
        assert!(valid_id("football:2026-12-04:galatasaray-caykur-rizespor"));
        assert!(valid_id("motorsport:2026-12-06:abu-dhabi-gp:qualifying"));
        assert!(!valid_id(""));
        assert!(!valid_id("a b"));
        assert!(!valid_id("../x"));
        assert!(!valid_id(&"x".repeat(201)));
        assert!(valid_kind("sports"));
        assert!(!valid_kind("Sports"));
        assert!(!valid_kind("a/b"));
        assert_eq!(seg("a b/ç"), "a%20b%2F%C3%A7");
    }

    #[test]
    fn deterministic_match_ids() {
        assert_eq!(
            build_team_match_id(
                "football",
                "2026-12-04",
                "Galatasaray SK",
                "Çaykur Rizespor"
            ),
            "football:2026-12-04:galatasaray-caykur-rizespor"
        );
        assert_eq!(
            build_team_match_id("football", "2026-12-04", "Bayern Munich", "SC Paderborn 07"),
            "football:2026-12-04:bayern-munich-paderborn"
        );
        assert_eq!(
            build_team_match_id(
                "basketball",
                "2026-12-04",
                "Fenerbahçe Beko",
                "FC Barcelona"
            ),
            "basketball:2026-12-04:fenerbahce-beko-barcelona"
        );
        assert_eq!(
            build_motorsport_id("2026-12-06", "Etihad Airways Abu Dhabi Grand Prix", None),
            "motorsport:2026-12-06:abu-dhabi-gp"
        );
        assert_eq!(
            build_motorsport_id("2026-03-08", "Qatar Airways Australian Grand Prix", None),
            "motorsport:2026-03-08:australian-gp"
        );
        assert_eq!(
            build_motorsport_id(
                "2026-11-29",
                "Qatar Airways Qatar Grand Prix",
                Some("qualifying")
            ),
            "motorsport:2026-11-29:qatar-gp:qualifying"
        );
        assert_eq!(
            clean_gp_display_name("Etihad Airways Abu Dhabi Grand Prix"),
            "Abu Dhabi Grand Prix"
        );
    }

    #[test]
    fn default_window_months() {
        // 2026-12-04: 30 gün geri 2026-11-04, 7 gün ileri 2026-12-11 → Kasım + Aralık.
        let today = days_from_civil(2026, 12, 4);
        assert_eq!(
            months_between(today - PAST_DAYS, today + AHEAD_DAYS),
            vec![(2026, 11), (2026, 12)]
        );
        let today = days_from_civil(2027, 1, 28);
        assert_eq!(
            months_between(today - PAST_DAYS, today + AHEAD_DAYS),
            vec![(2026, 12), (2027, 1), (2027, 2)]
        );
    }

    #[test]
    fn recent_first_order() {
        let now = days_from_civil(2026, 12, 4) * 86_400 + 12 * 3600;
        let card = |id: &str, date: &str, status: &str| MatchCard {
            id: id.into(),
            date: Some(date.into()),
            status: Some(status.into()),
            ..Default::default()
        };
        let mut v = [
            card("old", "2026-11-10T18:00Z", "final"),
            card("far", "2027-02-01T18:00Z", "pre"),
            card("soon", "2026-12-06T18:00Z", "pre"),
            card("live", "2026-12-04T11:00Z", "live"),
            card("yday", "2026-12-03T18:00Z", "final"),
            card("later", "2027-01-10T18:00Z", "pre"),
        ];
        v.sort_by_key(|c| recent_first_key(c, now));
        let ids: Vec<&str> = v.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["live", "soon", "yday", "old", "later", "far"]);
    }

    #[test]
    fn calendar_math_roundtrips() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        let d = days_from_civil(2026, 12, 3);
        assert_eq!(civil_from_days(d), (2026, 12, 3));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(parse_iso_secs("1970-01-01T01:02:03Z"), Some(3600 + 120 + 3));
    }

    #[test]
    fn sport_addon_detection_accepts_stream_only_sport_addons() {
        let stream_only = Addon {
            url: "https://sport.example/token/manifest.json".into(),
            name: "Sport RD".into(),
            types: vec!["sports".into()],
            resources: vec!["stream".into()],
            catalogs: Vec::new(),
        };
        let movie_only = Addon {
            url: "https://movies.example/manifest.json".into(),
            name: "Movies".into(),
            types: vec!["movie".into(), "series".into()],
            resources: vec!["stream".into()],
            catalogs: Vec::new(),
        };
        assert!(is_sport(&stream_only));
        assert!(!is_sport(&movie_only));
    }

    #[test]
    fn only_direct_http_streams() {
        let raw: Streams = serde_json::from_str(
            r#"{"streams":[
                {"name":"A","infoHash":"0123456789abcdef0123456789abcdef01234567","fileIdx":2},
                {"name":"B","url":"ftp://cdn.example/m.mp4"},
                {"name":"C","url":"https://cdn.example/m.mp4","audioTrack":2,
                 "chapters":[{"time":90,"title":"Gol"},{"t":10,"label":"Başlama"},{"time":-1}]},
                {"name":"D","url":"http://cdn.example/m.m3u8","behaviorHints":{"audioLang":"en"}}
            ]}"#,
        )
        .unwrap();
        let s: Vec<SportStream> = raw
            .streams
            .into_iter()
            .filter_map(|r| r.into_stream("x"))
            .collect();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "C");
        assert_eq!(
            s[0].chapters,
            vec![
                Chapter {
                    time: 10.0,
                    title: "Başlama".into()
                },
                Chapter {
                    time: 90.0,
                    title: "Gol".into()
                }
            ]
        );
        assert_eq!(s[0].audio.opts(), vec![("aid".into(), "2".into())]);
        assert_eq!(s[1].audio.opts(), vec![("alang".into(), "en,eng".into())]);
    }

    #[test]
    fn audio_lang_covers_both_code_forms() {
        let h = AudioHint {
            audio_lang: Some("ENG".into()),
            audio_track: None,
        };
        assert_eq!(h.opts(), vec![("alang".into(), "eng,en".into())]);
        assert_eq!(lang_aliases("ger"), "ger,de,deu");
        assert_eq!(lang_aliases("xx"), "xx");
    }

    #[test]
    fn catalog_extras_follow_the_manifest() {
        let c: crate::addons::Catalog = serde_json::from_str(
            r#"{"type":"sports","id":"football-archive","name":"Football",
                "extra":[{"name":"genre","isRequired":false,"options":["2026","Week 1"]},
                         {"name":"search"},{"name":"skip"}]}"#,
        )
        .unwrap();
        let base = "https://addon.example";
        assert_eq!(
            catalog_url(base, &c, &[]),
            "https://addon.example/catalog/sports/football-archive.json"
        );
        let extra = [
            ("genre".to_string(), "Week 1".to_string()),
            ("stage".to_string(), "x".to_string()), // katalogda yok: atlanır
            ("search".to_string(), " ".to_string()),
            ("skip".to_string(), "100".to_string()),
        ];
        assert_eq!(
            catalog_url(base, &c, &extra),
            "https://addon.example/catalog/sports/football-archive/genre=Week%201&skip=100.json"
        );
    }

    #[test]
    fn sample_meta_parses() {
        let m: MetaResp = serde_json::from_str(
            r#"{"meta":{"id":"match-01","type":"sports","name":"A vs B","season":"2026",
                "released":"2026-09-12T00:00:00.000Z","releaseInfo":"2026 - Week 1",
                "chapters":[{"time":300,"title":"Kick-off"},{"time":1200,"title":"Goal"}]}}"#,
        )
        .unwrap();
        let m = m.meta.unwrap();
        assert_eq!(m.id, "match-01");
        assert_eq!(clean_chapters(m.chapters).len(), 2);
    }

    #[test]
    fn audio_hint_rejects_junk() {
        let h = AudioHint {
            audio_lang: Some("en,ru;x".into()),
            audio_track: Some(0),
        };
        assert!(h.opts().is_empty());
    }
}
