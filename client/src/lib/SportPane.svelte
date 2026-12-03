<script lang="ts">
  // Spor: kullanıcının eklediği addon'lardan yalnız `sports` tipli kataloglar. Addon'lar
  // Film & Dizi ile aynı listeden (Sağlayıcı & addon'lar) eklenir; KONİ katalog içermez.
  // Odada maç kimliği paylaşılır: herkes maçı kendi addon'undan açar, zaman ortaktır.
  import {
    sportCatalog, sportCatalogs, sportMatch,
    type MatchCard, type MatchMeta, type SportCatalog, type SportStream,
  } from "./player";
  import DebridSettings from "./DebridSettings.svelte";
  import Icon from "./Icon.svelte";
  import { t, tx } from "./i18n.svelte";

  let { inRoom, onPlay, onExit, onError }: {
    inRoom: boolean;
    onPlay: (kind: string, id: string, title: string, url: string) => void;
    onExit: () => void;
    onError: (msg: string) => void;
  } = $props();

  let setup = $state(false);
  let catalogs = $state<SportCatalog[] | null>(null);
  let cur = $state<SportCatalog | null>(null);
  let cards = $state<MatchCard[]>([]);
  let loading = $state(false);
  let failed = $state(new Set<string>());

  async function loadCatalogs() {
    try {
      catalogs = await sportCatalogs();
      if (!cur || !catalogs.some((c) => c.addon === cur!.addon && c.id === cur!.id)) cur = catalogs[0] ?? null;
    } catch (e) {
      catalogs = [];
      onError(String(e));
    }
  }
  $effect(() => { loadCatalogs(); });

  // Katalog filtreleri (manifestteki `extra`): seçenekli olanlar açılır liste, `search` arama
  // kutusu, `skip` "Daha fazla". Zorunlu filtre ilk seçenekle başlar.
  let filters = $state<Record<string, string>>({});
  let query = $state("");
  let searched = $state("");
  let more = $state(false);
  const selects = $derived(cur?.extra.filter((e) => e.name !== "search" && e.name !== "skip" && e.options?.length) ?? []);
  const canSearch = $derived(!!cur?.extra.some((e) => e.name === "search"));
  const canPage = $derived(!!cur?.extra.some((e) => e.name === "skip"));
  const LABELS: Record<string, string> = { genre: "Tür", season: "Sezon", stage: "Aşama" };
  let catKey = "";
  $effect(() => {
    const c = cur;
    const k = c ? `${c.addon}|${c.id}` : "";
    if (k === catKey) return;
    catKey = k;
    filters = Object.fromEntries((c?.extra ?? []).filter((e) => e.isRequired && e.options?.length).map((e) => [e.name, e.options![0]]));
    query = "";
    searched = "";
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
    const p = params();
    cards = [];
    more = false;
    if (!c) return;
    const key = JSON.stringify([c.addon, c.id, p]);
    loadKey = key;
    loading = true;
    sportCatalog(c, p)
      .then((list) => { if (loadKey === key) { cards = list; more = canPage && list.length > 0; } })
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

  /** Açık maç: künye + kaynaklar. */
  let picked = $state<MatchCard | null>(null);
  let meta = $state<MatchMeta | null>(null);
  let streams = $state<SportStream[] | null>(null);
  let errors = $state<string[]>([]);
  async function pick(c: MatchCard) {
    picked = c;
    meta = null;
    streams = null;
    errors = [];
    try {
      const r = await sportMatch(c.type, c.id);
      if (picked !== c) return;
      meta = r.meta;
      streams = r.streams;
      errors = r.errors;
    } catch (e) {
      if (picked === c) { streams = []; errors = [String(e)]; }
    }
  }
  const title = $derived(meta?.name || picked?.name || picked?.id || "");
  const fmt = (s: number) => {
    const m = Math.floor(s / 60);
    return `${m}'${String(Math.floor(s % 60)).padStart(2, "0")}`;
  };

  function back() {
    if (setup) { setup = false; loadCatalogs(); }
    else if (picked) picked = null;
    else onExit();
  }
</script>

<div class="sp">
  <div class="top">
    <button class="back" onclick={back}><Icon name="back" size={14} />{setup ? t("Geri") : picked ? t("Maçlar") : t("Sinema")}</button>
    <h2><Icon name="trophy" size={18} /> {t("Spor")}</h2>
    {#if catalogs && catalogs.length > 1 && !picked && !setup}
      <div class="cats">
        {#each catalogs as c (c.addon + c.id)}
          <button class="chip" class:on={cur === c} title={c.addonName} onclick={() => (cur = c)}>{c.name}</button>
        {/each}
      </div>
    {:else}<span class="grow"></span>{/if}
    <button class="gear" onclick={() => (setup ? back() : (setup = true))} title={t("Sağlayıcı & addon'lar")}><Icon name="gear" size={15} /></button>
  </div>

  {#if setup}
    <div class="setup"><DebridSettings onChange={loadCatalogs} /></div>
  {:else if picked}
    <div class="detail">
      <div class="hero" style:background-image={meta?.background || picked.poster ? `url("${meta?.background || picked.poster}")` : null}>
        <div class="shade">
          <h3>{title}</h3>
          {#if meta?.releaseInfo || picked.releaseInfo}<small>{meta?.releaseInfo || picked.releaseInfo}</small>{/if}
          {#if meta?.description || picked.description}<p>{meta?.description || picked.description}</p>{/if}
        </div>
      </div>
      {#if meta?.chapters.length}
        <div class="marks">
          {#each meta.chapters as ch (ch.time)}<span><b>{fmt(ch.time)}</b> {ch.title}</span>{/each}
        </div>
      {/if}
      <h4>{t("Kaynaklar")} {#if inRoom}<span>{t("Odaya yalnız maç gider; herkes kendi addon'undan açar")}</span>{/if}</h4>
      {#if streams === null}
        <div class="hint">{t("Kaynaklar aranıyor…")}</div>
      {:else}
        {#each streams as s (s.url)}
          <div class="src">
            <div class="grow"><b>{s.name || s.addon}</b><small>{s.title || s.addon}</small></div>
            <button class="white" onclick={() => onPlay(picked!.type, picked!.id, title, s.url)}><Icon name="play" size={12} /> {t("Aç")}</button>
          </div>
        {:else}
          <div class="hint">{t("Bu maç için oynatılabilir kaynak yok. Yalnız doğrudan http(s) akışlar listelenir.")}</div>
        {/each}
        {#each errors as e}<div class="hint bad">{tx(e)}</div>{/each}
      {/if}
    </div>
  {:else if catalogs && catalogs.length === 0}
    <div class="intro">
      <Icon name="trophy" size={34} />
      <b>{t("Henüz spor katalogu yok")}</b>
      <p>{t("Addon'lar sayfasından spor katalogu sunan bir addon ekle; manifestinde \"sports\" tipi olan addon kendiliğinden burada görünür. KONİ kendi katalog ya da kaynak içermez.")}</p>
      <button class="white" onclick={() => (setup = true)}>{t("Addon ekle")}</button>
    </div>
  {:else}
    {#if selects.length || canSearch}
      <div class="filters">
        {#each selects as e (e.name)}
          <select value={filters[e.name] ?? ""} title={t(LABELS[e.name] ?? e.name)}
            onchange={(ev) => (filters = { ...filters, [e.name]: ev.currentTarget.value })}>
            {#if !e.isRequired}<option value="">{t(LABELS[e.name] ?? e.name)}: {t("Tümü")}</option>{/if}
            {#each e.options ?? [] as o}<option value={o}>{o}</option>{/each}
          </select>
        {/each}
        {#if canSearch}
          <input class="search" bind:value={query} placeholder={t("Maç ara…")}
            onkeydown={(ev) => ev.key === "Enter" && (searched = query.trim())} />
          {#if searched}<button class="chip" onclick={() => { query = ""; searched = ""; }}>{searched} ✕</button>{/if}
        {/if}
      </div>
    {/if}
    <div class="grid">
      {#each cards as c (c.id)}
        <button class="card" onclick={() => pick(c)}>
          <div class="pg" class:land={c.posterShape === "landscape"} class:sq={c.posterShape === "square"}>
            {#if c.poster && !failed.has(c.id)}
              <img src={c.poster} alt="" loading="lazy" referrerpolicy="no-referrer" onerror={() => (failed = new Set(failed).add(c.id))} />
            {:else}<Icon name="trophy" size={26} />{/if}
          </div>
          <b>{c.name || c.id}</b>
          {#if c.releaseInfo}<small>{c.releaseInfo}</small>{/if}
        </button>
      {:else}
        <div class="hint">{loading || catalogs === null ? t("Okunuyor…") : searched || Object.values(filters).some(Boolean) ? t("Bu filtreyle maç yok.") : t("Bu katalog boş.")}</div>
      {/each}
    </div>
    {#if more}<button class="more" disabled={loading} onclick={loadMore}>{loading ? t("Okunuyor…") : t("Daha fazla")}</button>{/if}
  {/if}
</div>

<style>
  .sp {
    position: absolute; inset: 0; padding: 26px 40px; overflow-y: auto; display: flex; flex-direction: column; gap: 18px;
    background: radial-gradient(60% 50% at 15% 0%, rgba(255, 159, 10, 0.1), transparent 70%), #08090b;
  }
  .top { display: flex; align-items: center; gap: 12px; flex: none; }
  .top h2 { margin: 0; font-size: 18px; font-weight: 800; display: inline-flex; gap: 8px; align-items: center; }
  .back { height: 40px; padding: 0 12px; border-radius: 11px; color: var(--text-2); font-weight: 600; display: inline-flex; align-items: center; gap: 6px; white-space: nowrap; }
  .gear { height: 40px; padding: 0 12px; border-radius: 11px; color: var(--text-2); }
  .grow { flex: 1; min-width: 0; }
  .cats { flex: 1; display: flex; gap: 6px; overflow-x: auto; }
  .chip { height: 30px; padding: 0 12px; border-radius: 15px; font-size: 12.5px; white-space: nowrap; color: var(--text-2); }
  .chip.on { background: rgba(255, 159, 10, 0.2); border-color: rgba(255, 159, 10, 0.6); color: var(--text); }
  .setup { max-width: 640px; }
  .intro { display: flex; flex-direction: column; gap: 10px; align-items: center; text-align: center; margin: 8vh auto 0; max-width: 440px; color: var(--text-2); }
  .intro b { font-size: 18px; color: var(--text); }
  .intro p { margin: 0; font-size: 13px; line-height: 1.5; }
  .hint { color: var(--text-3); font-size: 12.5px; }
  .hint.bad { color: var(--orange, #ff9f0a); }
  .filters { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .filters select { height: 32px; max-width: 220px; }
  .filters .search { height: 32px; width: 220px; }
  .more { align-self: center; height: 34px; padding: 0 18px; border-radius: 11px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); gap: 14px; align-items: start; }
  .card { display: flex; flex-direction: column; gap: 6px; align-items: stretch; text-align: left; padding: 8px; border-radius: 14px; height: auto; }
  .card b { font-size: 13px; font-weight: 650; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .card small { color: var(--text-3); font-size: 11.5px; }
  .pg { position: relative; aspect-ratio: 2 / 3; border-radius: 10px; overflow: hidden; background: rgba(255, 255, 255, 0.05); display: grid; place-items: center; color: var(--text-3); }
  .pg.land { aspect-ratio: 16 / 9; }
  .pg.sq { aspect-ratio: 1; }
  .pg img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }
  .detail { display: flex; flex-direction: column; gap: 14px; max-width: 900px; }
  .hero { border-radius: 16px; overflow: hidden; background: rgba(255, 255, 255, 0.05) center / cover no-repeat; min-height: 180px; display: flex; }
  .shade { flex: 1; display: flex; flex-direction: column; justify-content: flex-end; gap: 6px; padding: 20px; background: linear-gradient(transparent, rgba(0, 0, 0, 0.85)); }
  .shade h3 { margin: 0; font-size: 22px; font-weight: 800; letter-spacing: -0.02em; }
  .shade small { color: var(--text-2); }
  .shade p { margin: 0; color: var(--text-2); font-size: 13px; line-height: 1.5; max-width: 70ch; }
  .marks { display: flex; flex-wrap: wrap; gap: 6px; }
  .marks span { font-size: 12px; padding: 4px 10px; border-radius: 12px; background: rgba(255, 159, 10, 0.12); color: var(--text-2); }
  .marks b { color: var(--orange, #ff9f0a); font-variant-numeric: tabular-nums; }
  h4 { margin: 6px 0 0; font-size: 12px; font-weight: 650; text-transform: uppercase; letter-spacing: 0.06em; color: var(--text-2); }
  h4 span { text-transform: none; letter-spacing: 0; color: var(--text-3); font-weight: 500; margin-left: 8px; }
  .src { display: flex; align-items: center; gap: 12px; padding: 10px 14px; border-radius: 12px; background: rgba(255, 255, 255, 0.04); }
  .src b { display: block; font-weight: 600; white-space: pre-line; }
  .src small { display: block; color: var(--text-3); font-size: 11.5px; white-space: pre-line; }
  .src button { display: inline-flex; gap: 5px; align-items: center; }
</style>
