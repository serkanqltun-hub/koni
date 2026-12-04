<script lang="ts">
  // Spor: dahili spor kategorileri ve güncel maç fikstürü (Futbol, Basketbol, Motor Sporları) +
  // kurulu `sports` addon'larından ortak maç kimliği (`id`) üzerinden otomatik kaynak eşleştirme.
  // Film & Dizi (TitlesPane + MovieDetail + SourceHunt) mimarisiyle birebir aynı akış.
  import { untrack } from "svelte";
  import {
    addonsList, isSportAddon, sportCatalog, sportCatalogs, sportMatch,
    type MatchCard, type MatchMeta, type MatchSession, type SportCatalog, type SportStream,
  } from "./player";
  import DebridSettings from "./DebridSettings.svelte";
  import Icon from "./Icon.svelte";
  import { LADDER, type Quality, type Rung } from "./sources";
  import { TOP_KEY, loadTop } from "./hunt";
  import { prefs } from "./prefs.svelte";
  import { locale, t, tx } from "./i18n.svelte";

  let { inRoom, onPlay, onExit, onError }: {
    inRoom: boolean;
    onPlay: (kind: string, id: string, title: string, url: string) => void;
    onExit: () => void;
    onError: (msg: string) => void;
  } = $props();

  const BUILTIN = "builtin";
  const ALL_CAT: SportCatalog = { addon: BUILTIN, addonName: "KONİ", kind: "sports", id: "all", name: "Tümü", extra: [] };

  let setup = $state(false);
  let sportAddonCount = $state<number | null>(null);
  let catalogs = $state<SportCatalog[] | null>(null);
  let cur = $state<SportCatalog | null>(null);
  let cards = $state<MatchCard[]>([]);
  let loading = $state(false);
  let failed = $state(new Set<string>());

  async function refreshAddons() {
    try {
      const list = await addonsList();
      sportAddonCount = list.filter(isSportAddon).length;
    } catch {
      sportAddonCount = 0;
    }
  }

  async function loadCatalogs() {
    await refreshAddons();
    try {
      catalogs = await sportCatalogs();
      if (!cur || !catalogs.some((c) => c.addon === cur!.addon && c.id === cur!.id)) {
        cur = catalogs[0] ?? null;
      } else {
        cur = catalogs.find((c) => c.addon === cur!.addon && c.id === cur!.id) ?? cur;
      }
    } catch (e) {
      catalogs = [];
      onError(String(e));
    }
  }
  $effect(() => { loadCatalogs(); });

  // Katalog filtreleri: dahili kategorilerde pencere (Güncel / Sonuçlar / Fikstür) ve lig çipleri;
  // harici addon kataloglarında manifestteki açılır listeler ve sayfalama.
  let filters = $state<Record<string, string>>({});
  let query = $state("");
  let searched = $state("");
  let more = $state(false);

  const isBuiltin = $derived(cur?.addon === BUILTIN);
  const leagueExtra = $derived(isBuiltin ? cur?.extra.find((e) => e.name === "league") : undefined);
  const windowExtra = $derived(isBuiltin ? cur?.extra.find((e) => e.name === "window") : undefined);
  const extSelects = $derived(!isBuiltin ? (cur?.extra.filter((e) => e.name !== "search" && e.name !== "skip" && e.options?.length) ?? []) : []);
  const canPage = $derived(!isBuiltin && !!cur?.extra.some((e) => e.name === "skip"));
  const LABELS: Record<string, string> = { genre: "Tür", season: "Sezon", stage: "Aşama" };

  let catKey = "";
  $effect(() => {
    const c = cur;
    const k = c ? `${c.addon}|${c.id}` : "";
    if (k === catKey) return;
    catKey = k;
    filters = Object.fromEntries((c?.extra ?? []).filter((e) => e.isRequired && e.options?.length).map((e) => [e.name, e.options![0]]));
  });

  function params(skip = 0): [string, string][] {
    const p: [string, string][] = Object.entries(filters).filter(([, v]) => v);
    if (searched) p.push(["search", searched]);
    if (skip) p.push(["skip", String(skip)]);
    return p;
  }

  let loadKey = "";
  $effect(() => {
    const c = cur;
    const s = searched;
    const p = params();
    cards = [];
    more = false;
    if (!c) return;
    // Arama her zaman birleşik: dahili fikstür (takım/lig sezonu dahil) + spor addon'larının
    // `search` destekleyen katalogları; sonuçlar kimliğe göre tekilleştirilir.
    const target = s ? ALL_CAT : c;
    const reqParams: [string, string][] = s ? [["search", s]] : p;
    const key = JSON.stringify([target.addon, target.id, reqParams]);
    loadKey = key;
    loading = true;
    sportCatalog(target, reqParams)
      .then((list) => { if (loadKey === key) { cards = list; more = !s && canPage && list.length > 0; } })
      .catch((e) => onError(String(e)))
      .finally(() => { if (loadKey === key) loading = false; });
  });

  async function loadMore() {
    const c = cur;
    if (!c || loading) return;
    const key = loadKey;
    loading = true;
    try {
      const list = await sportCatalog(c, params(cards.length));
      if (loadKey !== key) return;
      const have = new Set(cards.map((x) => x.id));
      const fresh = list.filter((x) => !have.has(x.id));
      cards = [...cards, ...fresh];
      more = fresh.length > 0;
    } catch (e) {
      onError(String(e));
    } finally {
      if (loadKey === key) loading = false;
    }
  }

  function submitSearch() {
    searched = query.trim();
    if (picked) picked = null;
  }
  function clearSearch() {
    query = "";
    searched = "";
  }

  // ---- Maç detay ekranı ve otomatik kaynak eşleştirme ----

  interface ParsedSportStream {
    raw: SportStream;
    quality: Quality;
    fps: string | null;
    hdr: boolean;
    langTag: string | null;
    label: string;
  }

  function parseSportStream(s: SportStream): ParsedSportStream {
    const all = `${s.name}\n${s.title}`;
    const quality: Quality = /2160p|\b4k\b|\buhd\b/i.test(all) ? "4K"
      : /1440p|\b2k\b/i.test(all) ? "2K"
      : /1080[pi]|\bfhd\b/i.test(all) ? "1080p"
      : /720p/i.test(all) ? "720p" : "SD";
    const fpsMatch = all.match(/\b(50|60)\s*fps\b/i);
    const fps = fpsMatch ? `${fpsMatch[1]}fps` : /1080i/i.test(all) ? "1080i" : null;
    const hdr = /\bhdr10\+?|\bhdr\b|\bdv\b/i.test(all);
    const rawLang = s.audioLang?.toUpperCase()
      || (/\btürkçe|\btur\b|\btr\b/i.test(all) ? "TR"
      : /\beng\b|\benglish\b/i.test(all) ? "ENG"
      : /\bmulti\b/i.test(all) ? "MULTI"
      : /\bstadium\b|\bstadyum\b/i.test(all) ? "STADIUM" : null);
    const label = [s.name, s.title].map((x) => x.trim()).filter(Boolean).join(" · ") || s.addon;
    return { raw: s, quality, fps, hdr, langTag: rawLang, label };
  }

  let top = $state<Rung>(loadTop());
  $effect(() => { try { localStorage.setItem(TOP_KEY, top); } catch { /* depolama kapalı */ } });

  let picked = $state<MatchCard | null>(null);
  let activeSession = $state<MatchSession | null>(null);
  let meta = $state<MatchMeta | null>(null);
  let streams = $state<SportStream[] | null>(null);
  let errors = $state<string[]>([]);
  let matchLoading = $state(false);
  let needAddon = $state(false);
  let autoPlay = $state(false);
  let viewIdx = $state(0);
  let scoreRevealed = $state(false);
  let idCopied = $state(false);
  let matchReqToken = 0;

  const activeId = $derived(activeSession?.id || picked?.id || "");
  const title = $derived.by(() => {
    const base = meta?.name || picked?.name || picked?.id || "";
    if (activeSession && picked && activeSession.id !== picked.id && !base.includes(activeSession.name)) {
      return `${base} · ${activeSession.name}`;
    }
    return base;
  });

  const parsedStreams = $derived.by((): ParsedSportStream[] => {
    if (!streams) return [];
    const rungs = [...LADDER.slice(LADDER.indexOf(top)), "SD"] as readonly Quality[];
    const parsed = streams.map(parseSportStream);
    const within = parsed.filter((p) => rungs.includes(p.quality)).sort((a, b) => rungs.indexOf(a.quality) - rungs.indexOf(b.quality));
    const rest = parsed.filter((p) => !rungs.includes(p.quality));
    return [...within, ...rest];
  });

  const matched = $derived(parsedStreams[viewIdx] ?? parsedStreams[0] ?? null);

  async function loadMatchStreams(kind: string, id: string) {
    const my = ++matchReqToken;
    meta = null;
    streams = null;
    errors = [];
    viewIdx = 0;
    if ((sportAddonCount ?? 0) === 0) {
      matchLoading = false;
      return;
    }
    needAddon = false;
    matchLoading = true;
    try {
      const r = await sportMatch(kind, id);
      if (my !== matchReqToken) return;
      meta = r.meta;
      streams = r.streams;
      errors = r.errors;
      if (autoPlay && r.streams.length > 0 && picked) {
        autoPlay = false;
        const best = untrack(() => matched)?.raw ?? r.streams[0];
        onPlay(picked.type, id, untrack(() => title), best.url);
      }
    } catch (e) {
      if (my === matchReqToken) { streams = []; errors = [String(e)]; }
    } finally {
      if (my === matchReqToken) matchLoading = false;
    }
  }

  function pick(c: MatchCard) {
    picked = c;
    scoreRevealed = false;
    idCopied = false;
    autoPlay = false;
    needAddon = false;
    const defSess = c.sessions?.find((s) => s.id === c.id) ?? c.sessions?.[c.sessions.length - 1] ?? null;
    activeSession = defSess;
    loadMatchStreams(c.type, defSess?.id ?? c.id);
  }

  function selectSession(s: MatchSession) {
    if (!picked || activeSession?.id === s.id) return;
    activeSession = s;
    autoPlay = false;
    loadMatchStreams(picked.type, s.id);
  }

  function watchPicked() {
    if (!picked) return;
    if ((sportAddonCount ?? 0) === 0) {
      needAddon = true;
      return;
    }
    if (matched) {
      onPlay(picked.type, activeId, title, matched.raw.url);
      return;
    }
    autoPlay = true;
    if (!matchLoading) loadMatchStreams(picked.type, activeId);
  }

  function cycleStream() {
    if (!parsedStreams.length) return;
    viewIdx = (viewIdx + 1) % parsedStreams.length;
  }

  async function copyMatchId() {
    if (!activeId) return;
    try {
      await navigator.clipboard.writeText(activeId);
      idCopied = true;
      setTimeout(() => { idCopied = false; }, 1800);
    } catch { /* pano kapalı */ }
  }

  function closeSetup() {
    setup = false;
    loadCatalogs().then(() => {
      if (picked && (sportAddonCount ?? 0) > 0) {
        needAddon = false;
        loadMatchStreams(picked.type, activeId);
      }
    });
  }

  function back() {
    if (setup) return closeSetup();
    if (picked) { picked = null; matchReqToken++; matchLoading = false; autoPlay = false; return; }
    onExit();
  }

  // ---- Görsel ve tarih biçimlendirme ----

  const fmtChapter = (s: number) => `${Math.floor(s / 60)}'${String(Math.floor(s % 60)).padStart(2, "0")}`;
  const tint = (name: string) => [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 24);
  const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("");
  const qcls = (q: Quality) => (q === "4K" ? "k4" : q === "2K" ? "k2" : q === "1080p" ? "hd" : "");

  function fmtMatchDate(iso?: string | null, fallback?: string | null): string {
    if (!iso) return fallback ?? "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return fallback ?? iso;
    const loc = locale();
    const now = new Date();
    const sameDay = (a: Date, b: Date) =>
      a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
    const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
    const hm = iso.includes("T") ? d.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" }) : "";
    const dayPart = sameDay(d, now) ? t("Bugün")
      : sameDay(d, tomorrow) ? t("Yarın")
      : sameDay(d, yesterday) ? t("Dün")
      : d.toLocaleDateString(loc, { day: "numeric", month: "short", ...(d.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}) });
    return hm ? `${dayPart} · ${hm}` : dayPart;
  }

  function catLabel(cat?: string | null): string {
    if (cat === "football") return t("FUTBOL");
    if (cat === "basketball") return t("BASKETBOL");
    if (cat === "motorsport") return t("MOTOR SPORLARI");
    return t("SPOR");
  }
</script>

<div class="sp">
{#snippet posterArt(c: MatchCard, large = false)}
  {@const hc = c.homeColor || `hsl(${tint(c.homeTeam || c.name)} 58% 36%)`}
  {@const ac = c.awayColor || `hsl(${(tint(c.awayTeam || c.name) + 140) % 360} 58% 32%)`}
  <div class="art" class:lg={large} class:land={!large && c.posterShape === "landscape"} class:sq={!large && c.posterShape === "square"}
    style="--hc:{hc};--ac:{ac}">
    {#if c.league || c.category}
      <u class="lg-pill">{c.league || catLabel(c.category)}</u>
    {/if}
    {#if c.status === "live"}
      <span class="st-pill live"><i></i>{t("CANLI")}</span>
    {:else if c.status === "final"}
      <span class="st-pill fin">{t("BİTTİ")}</span>
    {/if}

    {#if c.poster && !failed.has(`p:${c.id}`)}
      <img class="full" src={c.poster} alt="" loading="lazy" referrerpolicy="no-referrer"
        onerror={() => (failed = new Set(failed).add(`p:${c.id}`))} />
    {:else if c.homeTeam && c.awayTeam}
      <div class="duel">
        <div class="crest">
          {#if c.homeLogo && !failed.has(`h:${c.id}`)}
            <img src={c.homeLogo} alt="" loading="lazy" referrerpolicy="no-referrer"
              onerror={() => (failed = new Set(failed).add(`h:${c.id}`))} />
          {:else}
            <span>{initials(c.homeTeam)}</span>
          {/if}
        </div>
        <em class="vs">VS</em>
        <div class="crest">
          {#if c.awayLogo && !failed.has(`a:${c.id}`)}
            <img src={c.awayLogo} alt="" loading="lazy" referrerpolicy="no-referrer"
              onerror={() => (failed = new Set(failed).add(`a:${c.id}`))} />
          {:else}
            <span>{initials(c.awayTeam)}</span>
          {/if}
        </div>
      </div>
      <div class="duel-names">
        <span>{c.homeTeam}</span>
        <span>{c.awayTeam}</span>
      </div>
    {:else if c.category === "motorsport"}
      <div class="gp">
        {#if c.leagueLogo && !failed.has(`l:${c.id}`)}
          <img class="gp-logo" src={c.leagueLogo} alt="" loading="lazy" referrerpolicy="no-referrer"
            onerror={() => (failed = new Set(failed).add(`l:${c.id}`))} />
        {:else}
          <Icon name="trophy" size={large ? 40 : 28} />
        {/if}
        {#if c.stage}<small class="gp-rnd">{c.stage}</small>{/if}
        <b class="gp-name">{c.name}</b>
        {#if c.venue}<span class="gp-ven">{c.venue}</span>{/if}
      </div>
    {:else}
      <div class="ph">
        <Icon name="trophy" size={large ? 40 : 28} />
        <span>{c.name}</span>
      </div>
    {/if}
  </div>
{/snippet}

  <div class="sp-top">
    <button class="back" onclick={back}>
      <Icon name="back" size={14} />{setup ? t("Geri") : picked ? t("Maçlar") : t("Sinema")}
    </button>
    <form class="q" onsubmit={(e) => { e.preventDefault(); submitSearch(); }}>
      <Icon name="search" size={17} />
      <input class="bare" placeholder={t("Maç, takım ya da yarış ara")} bind:value={query}
        oninput={() => { if (!query.trim() && searched) searched = ""; }} />
      {#if query}
        <button type="button" class="clear-q" onclick={clearSearch} title={t("Aramayı temizle")}><Icon name="x" size={14} /></button>
      {/if}
      <em>{t("Futbol · Basketbol · Motor")}</em>
    </form>
    <button class="gear" onclick={() => (setup ? closeSetup() : (setup = true))} title={t("Sağlayıcı & addon'lar")}>
      <i class:off={(sportAddonCount ?? 0) === 0}></i>
      {sportAddonCount === null ? t("Yükleniyor…") : sportAddonCount === 0 ? t("Spor addon yok · Kurulum") : t("{n} spor addon bağlı", { n: sportAddonCount })}
    </button>
  </div>

  {#if setup}
    <div class="stp">
      <span class="kick">{t("Spor · kurulum")}</span>
      <h2>{t("Spor yayın eklentini bağla")}</h2>
      <DebridSettings onChange={refreshAddons} />
      {#if (sportAddonCount ?? 0) > 0}
        <button class="white done" onclick={closeSetup}>{t("Hazır, fikstüre dön")}</button>
      {/if}
    </div>
  {:else if picked}
    <div class="md">
      <div class="tt">
        <div class="ps">{@render posterArt(picked, true)}</div>
        <div class="tt-r">
          <div class="info">
            <span class="kick">{[catLabel(picked.category), picked.league].filter(Boolean).join(" · ")}</span>
            <h2>{title}</h2>
            <div class="meta">
              {#if activeSession?.date || picked.date || picked.releaseInfo}
                <span>{fmtMatchDate(activeSession?.date ?? picked.date, meta?.releaseInfo ?? picked.releaseInfo)}</span>
              {/if}
              {#if picked.stage}<i></i><span class="pill">{picked.stage}</span>{/if}
              {#if picked.venue}<i></i><span>{picked.venue}</span>{/if}
              {#if picked.score}
                <i></i>
                {#if prefs.hideSpoilers && !scoreRevealed}
                  <button class="score-btn" onclick={() => (scoreRevealed = true)}>{t("Skoru göster")}</button>
                {:else}
                  <span class="score">{picked.score}</span>
                {/if}
              {/if}
            </div>
            {#if meta?.description && meta.description !== picked.description}
              <p class="ov">{meta.description}</p>
            {/if}
            <div class="acts-row">
              <button class="white play-main" disabled={matchLoading} onclick={watchPicked}>
                ▶ {matchLoading ? t("Kaynaklar aranıyor…") : t("İzle")}
              </button>
              <button class="id-chip" onclick={copyMatchId} title={t("Ortak maç kimliğini kopyala")}>
                <Icon name={idCopied ? "check" : "copy"} size={12} />
                <span>{idCopied ? t("Kimlik kopyalandı") : activeId}</span>
              </button>
            </div>
          </div>

          {#if picked.sessions && picked.sessions.length > 1}
            <div class="seas">
              {#each picked.sessions as s (s.id)}
                <button class:on={activeId === s.id} onclick={() => selectSession(s)}>{s.name}</button>
              {/each}
            </div>
          {/if}

          {#if meta?.chapters.length}
            <div class="marks">
              {#each meta.chapters as ch (ch.time)}
                <span><b>{fmtChapter(ch.time)}</b> {ch.title}</span>
              {/each}
            </div>
          {/if}

          {#if (sportAddonCount ?? 0) === 0}
            <div class="hunt warn-box">
              <div class="row">
                <div class="grow">
                  <span class="k">{t("Yayın eklentisi bağlı değil")}</span>
                  <h3>{needAddon ? t("İzlemek için spor addon'unu ekle") : t("Maç yayını için spor addon'u gerekli")}</h3>
                </div>
                <button class="white" onclick={() => (setup = true)}>{t("Addon ekle")}</button>
              </div>
              <div class="why">{t("Fikstür dahili olarak hazırdır; oynatma sırasında kurulu spor addon'larına bu maçın ortak kimliği gönderilerek yayın otomatik eşleştirilir.")}</div>
            </div>
          {:else if matchLoading}
            <div class="hunt">
              <div class="row">
                <div class="grow">
                  <span class="k">{t("Otomatik eşleştirme")}</span>
                  <h3>{t("Kurulu spor addon'larında yayın aranıyor…")}</h3>
                </div>
              </div>
              <div class="live"><i class="pulse"></i><span>/stream/{picked.type}/{activeId}.json</span></div>
            </div>
          {:else if matched}
            <div class="hunt ok">
              <div class="found">
                <span class="qbig {qcls(matched.quality)}">{matched.quality}</span>
                <div class="grow">
                  <span class="k okk">✓ {t("Kaynak eşleşti")} · {matched.raw.addon}</span>
                  <div class="rel" title={matched.label}>{matched.label}</div>
                  <div class="tags">
                    {#if matched.fps}<span>{matched.fps}</span>{/if}
                    {#if matched.hdr}<span>HDR</span>{/if}
                    {#if matched.langTag}<span class="tr">{matched.langTag}</span>{/if}
                    {#if parsedStreams.length > 1}<span>{viewIdx + 1} / {parsedStreams.length}</span>{/if}
                  </div>
                </div>
                <div class="acts">
                  <label class="sel" title={t("Tercih edilen en yüksek kalite")}>
                    <select bind:value={top}>{#each LADDER as q (q)}<option value={q}>{q}</option>{/each}</select>
                  </label>
                  {#if parsedStreams.length > 1}
                    <button onclick={cycleStream}>↻ {t("Başka kaynak")}</button>
                  {/if}
                  <button class="white big" onclick={() => onPlay(picked!.type, activeId, title, matched.raw.url)}>▶ {t("Oynat")}</button>
                </div>
              </div>
              {#if inRoom}
                <div class="why">{t("Odaya yalnız maç gider; herkes kendi addon'undan açar")}</div>
              {/if}
            </div>

            {#if parsedStreams.length > 1}
              <details class="manual">
                <summary>{t("Kaynakları kendim seçeyim")} <span>· {parsedStreams.length}</span></summary>
                <ul>
                  {#each parsedStreams as s, i (s.raw.url + i)}
                    <li>
                      <span class="q q-{qcls(s.quality) || 'sd'}">{s.quality}</span>
                      <span class="mrel" title={s.label}>{s.label}</span>
                      <span class="mtags">
                        {#if s.fps}<span>{s.fps}</span>{/if}
                        {#if s.langTag}<span class="tr">{s.langTag}</span>{/if}
                        <span>{s.raw.addon}</span>
                      </span>
                      <button class="sm" onclick={() => onPlay(picked!.type, activeId, title, s.raw.url)}>▶ {t("Oynat")}</button>
                    </li>
                  {/each}
                </ul>
              </details>
            {/if}
          {:else if streams !== null}
            <div class="hunt bad">
              <div class="row">
                <div class="grow">
                  <span class="k badk">{t("Yayın bulunamadı")}</span>
                  <h3>{t("Bu maç için oynatılabilir kaynak yok.")}</h3>
                </div>
                <button onclick={() => (setup = true)}>{t("Addon'lar")}</button>
                <button class="white" onclick={() => loadMatchStreams(picked!.type, activeId)}>↻ {t("Tekrar dene")}</button>
              </div>
              <div class="why">{t("Kurulu spor addon'ları bu maç kimliği için henüz hazır bir akış döndürmedi.")}</div>
              {#each errors as e (e)}<div class="why badk">{tx(e)}</div>{/each}
            </div>
          {/if}
        </div>
      </div>
    </div>
  {:else}
    {#if catalogs && catalogs.length > 0 && !searched}
      <div class="modes">
        {#each catalogs as c (c.addon + c.id)}
          <button class:on={cur === c} title={c.addon === BUILTIN ? c.name : `${c.name} (${c.addonName})`}
            onclick={() => (cur = c)}>
            {c.name}
            {#if c.addon !== BUILTIN}<small>{c.addonName}</small>{/if}
          </button>
        {/each}
      </div>
    {/if}

    {#if searched}
      <div class="lab">
        <b>{t("Arama sonuçları")} · “{searched}”</b>
        <button class="clr" onclick={clearSearch}><Icon name="x" size={13} /> {t("Aramayı temizle")}</button>
      </div>
    {:else if isBuiltin}
      <div class="bar-filters">
        {#if windowExtra?.options?.length}
          <div class="seg">
            {#each windowExtra.options as w (w)}
              <button class:on={(filters.window ?? windowExtra.options[0]) === w}
                onclick={() => (filters = { ...filters, window: w })}>{w}</button>
            {/each}
          </div>
        {/if}
        {#if leagueExtra?.options?.length}
          <div class="chips">
            <button class:on={!filters.league} onclick={() => (filters = { ...filters, league: "" })}>{t("Tümü")}</button>
            {#each leagueExtra.options as lg (lg)}
              <button class:on={filters.league === lg}
                onclick={() => (filters = { ...filters, league: filters.league === lg ? "" : lg })}>{lg}</button>
            {/each}
          </div>
        {/if}
      </div>
    {:else if extSelects.length}
      <div class="ext-filters">
        {#each extSelects as e (e.name)}
          <select value={filters[e.name] ?? ""} title={t(LABELS[e.name] ?? e.name)}
            onchange={(ev) => (filters = { ...filters, [e.name]: ev.currentTarget.value })}>
            {#if !e.isRequired}<option value="">{t(LABELS[e.name] ?? e.name)}: {t("Tümü")}</option>{/if}
            {#each e.options ?? [] as o (o)}<option value={o}>{o}</option>{/each}
          </select>
        {/each}
      </div>
    {/if}

    {#if loading && cards.length === 0}
      <div class="pgrid">
        {#each Array(12) as _, i (i)}<div class="sk"></div>{/each}
      </div>
    {:else if cards.length === 0}
      <div class="intro">
        <Icon name="trophy" size={32} />
        <b>{searched || Object.values(filters).some(Boolean) ? t("Bu filtreyle maç yok.") : t("Bu katalog boş.")}</b>
      </div>
    {:else}
      <div class="pgrid">
        {#each cards as c (c.id)}
          <button class="pg" title={c.name} onclick={() => pick(c)}>
            {@render posterArt(c, false)}
            <b>{c.name || c.id}</b>
            <small>{fmtMatchDate(c.date, c.releaseInfo)}{c.stage && !c.releaseInfo?.includes(c.stage) ? ` · ${c.stage}` : ""}</small>
          </button>
        {/each}
      </div>
      {#if more}
        <button class="more" disabled={loading} onclick={loadMore}>{loading ? t("Okunuyor…") : t("Daha fazla")}</button>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .sp {
    position: absolute; inset: 0; padding: 26px 40px; overflow-y: auto; display: flex; flex-direction: column; gap: 18px;
    background: radial-gradient(60% 50% at 15% 0%, rgba(255, 159, 10, 0.11), transparent 70%), #08090b;
  }
  .sp-top { display: flex; align-items: center; gap: 12px; flex: none; }
  .back { height: 40px; padding: 0 12px; border-radius: 11px; color: var(--text-2); font-weight: 600; display: inline-flex; align-items: center; gap: 6px; white-space: nowrap; }
  .q {
    flex: 1; height: 46px; border-radius: 14px; background: rgba(255, 255, 255, 0.07); border: 1px solid rgba(255, 255, 255, 0.2);
    display: flex; align-items: center; gap: 10px; padding: 0 16px; color: var(--text-2);
  }
  .q:focus-within { border-color: rgba(255, 159, 10, 0.65); }
  .q input.bare, .q input.bare:focus-visible { flex: 1; min-width: 0; height: 100%; background: none; border: 0; padding: 0; font-size: 14.5px; color: var(--text); box-shadow: none; outline: none; border-radius: 0; }
  .q em { font-style: normal; color: var(--text-3); font-size: 12px; white-space: nowrap; }
  .clear-q { background: none; border: 0; padding: 4px; color: var(--text-3); cursor: pointer; display: flex; align-items: center; }
  .clear-q:hover { color: var(--text); }
  .gear { height: 46px; padding: 0 14px; border-radius: 14px; display: flex; align-items: center; gap: 8px; color: var(--text-2); font-weight: 600; white-space: nowrap; }
  .gear i { width: 8px; height: 8px; border-radius: 50%; background: var(--green); box-shadow: 0 0 8px var(--green); }
  .gear i.off { background: var(--orange, #ff9f0a); box-shadow: 0 0 8px var(--orange, #ff9f0a); }

  .modes { display: flex; gap: 20px; border-bottom: 1px solid var(--line); overflow-x: auto; flex: none; }
  .modes button {
    height: 36px; padding: 0 2px; border: 0; border-radius: 0; background: none; font-size: 14px; font-weight: 750;
    color: var(--text-3); box-shadow: inset 0 -2px 0 transparent; white-space: nowrap; display: inline-flex; align-items: center; gap: 6px;
  }
  .modes button small { font-size: 11px; font-weight: 600; padding: 1px 6px; border-radius: 6px; background: rgba(255, 255, 255, 0.06); color: var(--text-3); }
  .modes button:hover { color: var(--text); }
  .modes button.on { color: var(--text); box-shadow: inset 0 -2px 0 #ff9f0a; }

  .bar-filters { display: flex; gap: 12px; align-items: flex-start; flex-wrap: wrap; }
  .seg { display: flex; flex: none; padding: 3px; border-radius: 10px; background: rgba(255, 255, 255, 0.06); border: 1px solid var(--line); }
  .seg button { height: 26px; padding: 0 12px; border: 0; border-radius: 8px; font-size: 12px; font-weight: 650; color: var(--text-2); background: none; }
  .seg button.on { background: #fff; color: #000; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chips button { height: 30px; padding: 0 12px; border-radius: 99px; font-size: 12px; font-weight: 600; color: var(--text-2); background: rgba(255, 255, 255, 0.05); border: 1px solid var(--line); }
  .chips button:hover { color: var(--text); background: rgba(255, 255, 255, 0.1); }
  .chips button.on { background: #fff; color: #000; border-color: #fff; }
  .ext-filters { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .ext-filters select { height: 32px; max-width: 220px; }
  .lab { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .lab b { font-size: 15px; font-weight: 750; }
  .clr { height: 30px; padding: 0 12px; border-radius: 9px; font-size: 12px; display: inline-flex; align-items: center; gap: 5px; color: var(--text-2); }

  .pgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(156px, 1fr)); gap: 18px 14px; align-items: start; }
  .sk { aspect-ratio: 2 / 3; border-radius: 12px; background: rgba(255, 255, 255, 0.04); }
  .pg { display: flex; flex-direction: column; gap: 5px; padding: 0; border: 0; background: transparent; text-align: left; min-width: 0; height: auto; }
  .pg b { font-size: 13px; font-weight: 650; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; margin-top: 4px; }
  .pg small { color: var(--text-3); font-size: 11.5px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .art {
    position: relative; aspect-ratio: 2 / 3; border-radius: 12px; overflow: hidden; padding: 12px 10px;
    background:
      radial-gradient(85% 65% at 15% 22%, color-mix(in srgb, var(--hc) 62%, transparent), transparent 72%),
      radial-gradient(85% 65% at 88% 78%, color-mix(in srgb, var(--ac) 62%, transparent), transparent 72%),
      linear-gradient(165deg, #151821, #090b0f);
    box-shadow: 0 14px 34px rgba(0, 0, 0, 0.5), 0 0 0 1px rgba(255, 255, 255, 0.08);
    display: flex; flex-direction: column; justify-content: center; align-items: center; gap: 10px;
    transition: box-shadow 0.2s, transform 0.22s;
  }
  .pg:hover .art { box-shadow: 0 0 0 3px #fff, 0 14px 34px rgba(0, 0, 0, 0.55); transform: translateY(-2px); }
  .art.land { aspect-ratio: 16 / 9; }
  .art.sq { aspect-ratio: 1; }
  .art.lg { border-radius: 15px; padding: 20px 16px; box-shadow: 0 30px 70px rgba(0, 0, 0, 0.6), 0 0 0 1px rgba(255, 255, 255, 0.09); }
  .art img.full { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }

  .lg-pill {
    position: absolute; z-index: 2; top: 8px; left: 8px; max-width: calc(100% - 70px); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    text-decoration: none; font-size: 9.5px; font-weight: 800; letter-spacing: 0.03em; padding: 3px 7px; border-radius: 6px;
    background: rgba(0, 0, 0, 0.62); backdrop-filter: blur(6px); color: rgba(255, 255, 255, 0.92);
  }
  .st-pill {
    position: absolute; z-index: 2; top: 8px; right: 8px; font-size: 9.5px; font-weight: 850; padding: 3px 7px; border-radius: 6px;
    display: inline-flex; align-items: center; gap: 4px; letter-spacing: 0.04em;
  }
  .st-pill.live { background: #ff3b30; color: #fff; }
  .st-pill.live i { width: 5px; height: 5px; border-radius: 50%; background: #fff; }
  .st-pill.fin { background: rgba(255, 255, 255, 0.14); color: rgba(255, 255, 255, 0.85); backdrop-filter: blur(6px); }

  .duel { position: relative; z-index: 1; display: flex; align-items: center; justify-content: center; gap: 8px; width: 100%; margin-top: 12px; }
  .crest {
    width: 54px; height: 54px; border-radius: 14px; background: rgba(255, 255, 255, 0.08); border: 1px solid rgba(255, 255, 255, 0.12);
    display: grid; place-items: center; padding: 7px; box-sizing: border-box; flex: none;
  }
  .art.lg .crest { width: 72px; height: 72px; border-radius: 18px; padding: 10px; }
  .crest img { width: 100%; height: 100%; object-fit: contain; filter: drop-shadow(0 4px 10px rgba(0, 0, 0, 0.45)); }
  .crest span { font-size: 15px; font-weight: 900; color: #fff; letter-spacing: -0.02em; }
  .vs { font-style: normal; font-size: 10px; font-weight: 900; color: rgba(255, 255, 255, 0.48); letter-spacing: 0.08em; }
  .duel-names {
    position: relative; z-index: 1; width: 100%; display: flex; flex-direction: column; gap: 2px; text-align: center;
    padding: 0 4px; margin-top: 4px;
  }
  .duel-names span { font-size: 11.5px; font-weight: 750; color: rgba(255, 255, 255, 0.92); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .art.lg .duel-names span { font-size: 13.5px; }

  .gp { position: relative; z-index: 1; display: flex; flex-direction: column; align-items: center; text-align: center; gap: 6px; padding: 14px 6px 4px; color: #fff; }
  .gp-logo { width: 52px; height: 36px; object-fit: contain; filter: drop-shadow(0 4px 12px rgba(0, 0, 0, 0.5)); }
  .art.lg .gp-logo { width: 70px; height: 48px; }
  .gp-rnd { font-size: 10px; font-weight: 800; text-transform: uppercase; letter-spacing: 0.08em; color: #ff9f0a; }
  .gp-name { font-size: 13.5px; font-weight: 850; line-height: 1.2; display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  .art.lg .gp-name { font-size: 17px; }
  .gp-ven { font-size: 10.5px; color: rgba(255, 255, 255, 0.65); display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }

  .ph { display: flex; flex-direction: column; align-items: center; gap: 8px; text-align: center; padding: 12px; color: rgba(255, 255, 255, 0.85); }
  .ph span { font-size: 13px; font-weight: 750; line-height: 1.25; }

  .more { align-self: center; height: 36px; padding: 0 20px; border-radius: 11px; font-weight: 650; }
  .intro { display: flex; flex-direction: column; gap: 10px; align-items: center; text-align: center; margin: 8vh auto 0; max-width: 440px; color: var(--text-2); }
  .intro b { font-size: 17px; color: var(--text); }

  /* Kurulum görünümü (TitlesPane .stp ile uyumlu) */
  .stp { max-width: 640px; width: 100%; margin: 2vh auto 0; display: flex; flex-direction: column; gap: 12px; }
  .kick { color: var(--text-2); font-size: 12px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.08em; }
  .stp h2 { margin: 0; font-size: 28px; font-weight: 900; letter-spacing: -0.03em; }
  .done { align-self: flex-start; margin-top: 6px; }

  /* Detay görünümü (MovieDetail + SourceHunt ile uyumlu) */
  .md { display: flex; flex-direction: column; gap: 24px; max-width: 1040px; }
  .tt { display: grid; grid-template-columns: minmax(160px, 220px) minmax(0, 1fr); gap: 28px; align-items: start; }
  .ps { position: sticky; top: 0; }
  .tt-r { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
  .info { display: flex; flex-direction: column; gap: 10px; }
  .info h2 { margin: 0; font-size: 32px; font-weight: 900; letter-spacing: -0.03em; line-height: 1.08; }
  .meta { display: flex; gap: 9px; align-items: center; color: rgba(255, 255, 255, 0.82); font-size: 13.5px; flex-wrap: wrap; }
  .meta i { width: 4px; height: 4px; border-radius: 50%; background: var(--text-3); }
  .pill { padding: 2px 9px; border-radius: 99px; border: 1px solid var(--line-2); font-size: 12px; color: var(--text-2); }
  .score { font: 800 13px var(--font-mono); padding: 2px 9px; border-radius: 8px; background: rgba(255, 159, 10, 0.18); color: #ffb340; }
  .score-btn { height: 24px; padding: 0 9px; border-radius: 8px; font-size: 11.5px; font-weight: 650; color: var(--text-2); }
  .ov { margin: 0; color: rgba(255, 255, 255, 0.8); line-height: 1.5; font-size: 13.5px; max-width: 70ch; white-space: pre-line; }
  .acts-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-top: 2px; }
  .play-main { height: 42px; padding: 0 24px; border-radius: 12px; font-size: 15px; font-weight: 750; }
  .id-chip {
    height: 32px; padding: 0 11px; border-radius: 9px; background: rgba(255, 255, 255, 0.05); border: 1px solid var(--line);
    color: var(--text-3); font: 500 11.5px var(--font-mono); display: inline-flex; align-items: center; gap: 6px; max-width: 100%;
  }
  .id-chip span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .id-chip:hover { color: var(--text); border-color: var(--line-2); }

  .seas { display: flex; flex-wrap: wrap; gap: 6px; }
  .seas button { padding: 5px 12px; height: auto; border-radius: 99px; font-weight: 650; font-size: 12.5px; color: var(--text-2); }
  .seas button.on { background: #fff; color: #000; border-color: #fff; }

  .marks { display: flex; flex-wrap: wrap; gap: 6px; }
  .marks span { font-size: 12px; padding: 4px 10px; border-radius: 12px; background: rgba(255, 159, 10, 0.12); color: var(--text-2); }
  .marks b { color: var(--orange, #ff9f0a); font-variant-numeric: tabular-nums; }

  /* SourceHunt tarzı otomatik eşleşme kutusu */
  .hunt {
    border-radius: 20px; border: 1px solid var(--line-2); padding: 18px 20px; display: flex; flex-direction: column; gap: 12px;
    background: linear-gradient(120deg, rgba(255, 159, 10, 0.14), rgba(255, 255, 255, 0.03) 60%);
  }
  .hunt.ok { background: linear-gradient(120deg, rgba(48, 209, 88, 0.16), rgba(255, 255, 255, 0.03) 60%); border-color: rgba(48, 209, 88, 0.45); }
  .hunt.bad { background: linear-gradient(120deg, rgba(255, 105, 97, 0.13), rgba(255, 255, 255, 0.03) 60%); border-color: rgba(255, 105, 97, 0.35); }
  .hunt.warn-box { border-color: rgba(255, 159, 10, 0.4); }
  .row { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .grow { flex: 1; min-width: 0; }
  .k { color: var(--text-2); font-size: 11px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.08em; }
  .okk { color: var(--green); }
  .badk { color: var(--red, #ff453a); }
  .hunt h3 { margin: 2px 0 0; font-size: 19px; font-weight: 850; letter-spacing: -0.02em; }
  .why { font-size: 12px; color: var(--text-3); }
  .live { display: flex; align-items: center; gap: 10px; font: 500 12px var(--font-mono); color: var(--text-2); }
  .pulse { width: 7px; height: 7px; border-radius: 50%; background: #ff9f0a; box-shadow: 0 0 0 4px rgba(255, 159, 10, 0.22); flex: none; }

  .found { display: flex; align-items: center; gap: 16px; flex-wrap: wrap; }
  .qbig { width: 68px; height: 68px; border-radius: 17px; display: grid; place-items: center; font-weight: 900; font-size: 18px; flex: none; background: rgba(255, 255, 255, 0.1); }
  .qbig.hd { background: rgba(100, 210, 255, 0.14); color: #64d2ff; border: 1px solid rgba(100, 210, 255, 0.35); }
  .qbig.k2 { background: rgba(255, 159, 10, 0.16); color: #ff9f0a; border: 1px solid rgba(255, 159, 10, 0.4); }
  .qbig.k4 { background: linear-gradient(135deg, #ffd60a, #ff9f0a); color: #000; }
  .rel { margin-top: 3px; font: 600 13px var(--font-mono); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tags { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 6px; }
  .tags span { padding: 2px 8px; border-radius: 6px; background: var(--glass-2); font-size: 11.5px; font-weight: 600; color: var(--text-2); }
  .tags span.tr { background: rgba(255, 159, 10, 0.2); color: #ffb340; }
  .acts { display: flex; align-items: center; gap: 8px; flex: none; }
  .big { height: 48px; padding: 0 24px; font-size: 15px; font-weight: 800; border-radius: 14px; }
  .sel { display: inline-flex; align-items: center; padding: 0 6px; height: 38px; border-radius: 10px; border: 1px solid var(--line-2); background: rgba(0, 0, 0, 0.3); }
  .sel select { background: transparent; border: 0; color: var(--text); font-weight: 700; font-size: 12.5px; height: 32px; }
  .sel option { background: #1b1c20; }

  .manual { margin-top: 4px; }
  .manual summary { cursor: pointer; width: fit-content; font-size: 12.5px; font-weight: 600; color: var(--text-3); padding: 4px 2px; list-style: none; }
  .manual summary::before { content: "›"; display: inline-block; margin-right: 6px; transition: transform 0.15s; }
  .manual[open] summary::before { transform: rotate(90deg); }
  .manual summary:hover { color: var(--text-2); }
  .manual summary span { color: var(--text-3); font-weight: 500; }
  .manual ul { list-style: none; margin: 6px 0 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-height: 320px; overflow-y: auto; }
  .manual li { display: flex; align-items: center; gap: 12px; padding: 7px 8px 7px 12px; border-radius: 10px; border: 1px solid var(--line); background: rgba(0, 0, 0, 0.22); }
  .manual .q { font-weight: 900; font-size: 12.5px; width: 46px; flex: none; }
  .q-k4 { color: var(--yellow); } .q-k2 { color: #ff9f0a; } .q-hd { color: #64d2ff; } .q-sd { color: var(--text-2); }
  .mrel { flex: 1; min-width: 0; font: 500 12px var(--font-mono); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--text-2); }
  .mtags { display: flex; gap: 5px; flex: none; }
  .mtags span { padding: 1px 7px; border-radius: 6px; background: var(--glass-2); font-size: 11px; font-weight: 600; color: var(--text-3); white-space: nowrap; }
  .mtags span.tr { background: rgba(255, 159, 10, 0.18); color: #ffb340; }
  .sm { height: 32px; padding: 0 12px; font-size: 12px; }

  @media (max-width: 820px) {
    .sp { padding: 18px 20px; }
    .tt { grid-template-columns: 1fr; }
    .ps { max-width: 220px; position: static; }
  }
</style>
