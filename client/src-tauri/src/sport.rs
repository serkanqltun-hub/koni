//! Spor sekmesi: kullanıcının eklediği addon'lardan `sports` tipli kataloglar.
//!
//! Addon'lar Ayarlar'daki aynı listeden gelir (`addons.json`); manifestinde `sports`
//! katalogu olan addon kendiliğinden burada görünür. KONİ hiçbir katalog ya da kaynak
//! içermez. Yalnız doğrudan http(s) akışlar oynatılır; başka türdeki girdiler atlanır.
//!
//! Odada video adresi değil katalogdaki maç kimliği paylaşılır (`media.kind: "match"`,
//! p0.29): herkes aynı maçı kendi addon'undan açar, oda saati ortaktır.
//!
//! Şema eklemeleri (meta ya da stream nesnesinde, hepsi isteğe bağlı):
//! - `chapters: [{ "time": 754, "title": "Gol 1-0" }]` → seekbar'da işaret.
//! - `audioLang: "en"` ya da `audioTrack: 2` (1 tabanlı) → açılıştaki ses izi.

use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

use crate::addons::{get_json, Addon, Extra};
use crate::i18n::trs;

/// Spor kataloglarının tipi.
pub const SPORTS: &str = "sports";

/// Addon spor katalogu sunuyor mu.
pub fn is_sport(a: &Addon) -> bool {
    !a.catalogs.is_empty()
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

/// Katalog tipi: kısa, küçük harf (`sports`).
pub fn valid_kind(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Maç kimliği (`ucl-1617-qf2-rma-bay`): boşluksuz, en çok 200 bayt, yol ayırıcısız.
/// Sunucudaki `matchID` ile aynı kural.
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
    /// Manifestteki filtreler (`genre`, `season`, `search`, `skip`…).
    pub extra: Vec<Extra>,
}

pub fn catalogs(dir: &Path) -> Vec<SportCatalog> {
    addons(dir)
        .into_iter()
        .flat_map(|a| {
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
        })
        .collect()
}

/// Katalogdaki maç kartı.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Deserialize)]
struct Metas {
    #[serde(default)]
    metas: Vec<MatchCard>,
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

pub async fn catalog(
    dir: &Path,
    addon: &str,
    kind: &str,
    id: &str,
    extra: &[(String, String)],
) -> Result<Vec<MatchCard>, String> {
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

/// İlk yanıt veren addon'un künyesi; yoksa `None`.
pub async fn meta(list: &[Addon], kind: &str, id: &str) -> Option<MatchMeta> {
    let calls = list.iter().filter(|a| offers(a, "meta")).map(|a| {
        let url = format!("{}/meta/{}/{}.json", a.base(), seg(kind), seg(id));
        async move { get_json::<MetaResp>(&url).await }
    });
    futures_util::future::join_all(calls)
        .await
        .into_iter()
        .find_map(|r| r.ok().and_then(|m| m.meta))
        .map(|mut m| {
            m.chapters = clean_chapters(m.chapters);
            m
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
        Some(SportStream {
            addon: addon.to_string(),
            name: self.name,
            title,
            url,
            chapters: clean_chapters(self.chapters),
            audio: self.audio.or(self.behavior_hints.unwrap_or_default()),
        })
    }
}

#[derive(Serialize)]
pub struct StreamList {
    pub streams: Vec<SportStream>,
    /// Yanıt vermeyen addon'lar ("ad: hata").
    pub errors: Vec<String>,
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
    out
}

// ---------------------------------------------------------------- açma

/// Açanın listeden seçtiği kaynak (maç kimliği → adres): odada da kendisi bunu açar,
/// diğerleri kendi addon'larının ilk kaynağını.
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

/// Maçı bu bilgisayarın addon'larıyla çözer: seçilen (yoksa ilk) doğrudan akış, künyedeki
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
            "Spor için önce Addon'lar sayfasından bir spor katalogu ekle",
            "Add a sports catalog on the Addons page first",
        )
        .into());
    }
    let (meta, found) =
        futures_util::future::join(meta(&list, kind, id), streams(&list, kind, id)).await;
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
    let s = all.swap_remove(pick);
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
