<script lang="ts">
  import Icon from './Icon.svelte'
  import CaptureBar from './CaptureBar.svelte'
  import ParsePanel from './ParsePanel.svelte'
  import ParseResult from './ParseResult.svelte'
  import ActivityPanel from './ActivityPanel.svelte'
  import EffortSlider from './EffortSlider.svelte'
  import HistoryThumbnail from './HistoryThumbnail.svelte'
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import { formatClock } from '../lib/format'
  import { openExternal } from '../lib/backend'
  import { isDouyinPageURL } from '../lib/url'

  const recent = $derived(app.history.slice(0, 5))
  const canOpenDouyin = $derived(
    isDouyinPageURL(app.url) && ['platform-blocked', 'authentication'].includes(app.parseErrorKind),
  )

  let dragging = $state(false)
  let dragDepth = 0

  let railEl = $state<HTMLElement | null>(null)
  let canScrollLeft = $state(false)
  let canScrollRight = $state(false)
  let railDragging = $state(false)
  let railStartX = 0
  let railStartScroll = 0
  let railMoved = false

  function syncRailNav(): void {
    if (!railEl) {
      canScrollLeft = false
      canScrollRight = false
      return
    }
    const max = railEl.scrollWidth - railEl.clientWidth
    canScrollLeft = railEl.scrollLeft > 4
    canScrollRight = max - railEl.scrollLeft > 4
  }

  function scrollRail(dir: -1 | 1): void {
    if (!railEl) return
    const step = Math.max(220, Math.round(railEl.clientWidth * 0.68))
    railEl.scrollBy({ left: dir * step, behavior: 'smooth' })
  }

  function onRailPointerDown(event: PointerEvent): void {
    if (!railEl || event.button !== 0) return
    railDragging = true
    railMoved = false
    railStartX = event.clientX
    railStartScroll = railEl.scrollLeft
  }

  function onRailPointerMove(event: PointerEvent): void {
    if (!railDragging || !railEl) return
    const dx = event.clientX - railStartX
    if (Math.abs(dx) > 5) railMoved = true
    if (railMoved) {
      railEl.scrollLeft = railStartScroll - dx
    }
  }

  function onRailPointerEnd(): void {
    railDragging = false
  }

  function onRailWheel(event: WheelEvent): void {
    if (!railEl) return
    if (Math.abs(event.deltaY) > Math.abs(event.deltaX) && railEl.scrollWidth > railEl.clientWidth) {
      event.preventDefault()
      railEl.scrollLeft += event.deltaY
    }
  }

  $effect(() => {
    void recent.length
    queueMicrotask(syncRailNav)
  })

  function isLinkDrag(event: DragEvent): boolean {
    const types = event.dataTransfer?.types
    if (!types) return false
    return Array.from(types).some((type) => type === 'text/uri-list' || type === 'text/plain')
  }

  function onDragEnter(event: DragEvent): void {
    if (!isLinkDrag(event)) return
    event.preventDefault()
    dragDepth += 1
    dragging = true
  }

  function onDragOver(event: DragEvent): void {
    if (!isLinkDrag(event)) return
    event.preventDefault()
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy'
  }

  function onDragLeave(event: DragEvent): void {
    if (!isLinkDrag(event)) return
    dragDepth = Math.max(0, dragDepth - 1)
    if (dragDepth === 0) dragging = false
  }

  function onDrop(event: DragEvent): void {
    event.preventDefault()
    dragDepth = 0
    dragging = false
    const text =
      event.dataTransfer?.getData('text/uri-list') || event.dataTransfer?.getData('text/plain') || ''
    if (!text.trim()) return
    app.url = text.trim()
    app.parse()
  }

  function onWindowDragOver(event: DragEvent): void {
    if (isLinkDrag(event)) event.preventDefault()
  }

  function onWindowDrop(event: DragEvent): void {
    if (isLinkDrag(event)) event.preventDefault()
  }

  function endDrag(): void {
    dragging = false
    dragDepth = 0
  }

  function openRecent(): void {
    if (railMoved) {
      railMoved = false
      return
    }
    app.setTab('history')
  }

  function openCookieSettings(): void {
    app.setTab('settings')
    app.settingsSection = 'network'
  }

</script>

<svelte:window
  ondragover={onWindowDragOver}
  ondrop={onWindowDrop}
  ondragend={endDrag}
/>

<div
  class="download-view"
  ondragenter={onDragEnter}
  ondragover={onDragOver}
  ondragleave={onDragLeave}
  ondrop={onDrop}
>
  {#if dragging}
    <div class="drop-overlay" aria-hidden="true">
      <div class="drop-frame">
        <Icon name="move_to_inbox" size={26} />
        <strong>{t('drop.title')}</strong>
        <span>{t('drop.hint')}</span>
      </div>
    </div>
  {/if}

  {#if app.parseState === 'idle'}
    <section class="home">
      <h1 class="sr-only">{t('nav.download')}</h1>

      <div class="capture-block">
        <CaptureBar />

        <div class="accel-strip">
          <EffortSlider
            compact
            label={t('settings.accel')}
            value={app.settings.maxConnections}
            onchange={(value) => app.updateSetting('maxConnections', value)}
          />
        </div>
      </div>

      <ActivityPanel />

      <section class="recent">
        <div class="section-head">
          <div class="section-title">
            <span class="section-label">{t('hero.recent')}</span>
            <span class="section-count num">{String(recent.length).padStart(2, '0')}</span>
          </div>
          <button class="link-btn" onclick={() => app.setTab('history')}>
            {t('hero.recentAll')}
            <Icon name="arrow_forward" size={13} />
          </button>
        </div>

        {#if recent.length === 0}
          <div class="recent-empty">
            <span class="recent-empty-icon"><Icon name="history" size={20} /></span>
            <div class="recent-empty-copy">
              <strong>{t('history.empty')}</strong>
              <span>{t('history.emptyHint')}</span>
            </div>
          </div>
        {:else}
          <div class="recent-rail-wrap">
            {#if canScrollLeft}
              <button
                type="button"
                class="rail-nav rail-nav--left"
                aria-label={t('hero.recentPrev')}
                onclick={() => scrollRail(-1)}
              >
                <Icon name="chevron_left" size={18} />
              </button>
            {/if}

            <div
              bind:this={railEl}
              class="recent-rail"
              class:is-dragging={railDragging}
              onscroll={syncRailNav}
              onpointerdown={onRailPointerDown}
              onpointermove={onRailPointerMove}
              onpointerup={onRailPointerEnd}
              onpointercancel={onRailPointerEnd}
              onwheel={onRailWheel}
            >
              {#each recent as item, index (item.id)}
                <button
                  type="button"
                  class="recent-card"
                  title={t('history.view')}
                  onclick={openRecent}
                >
                  <span class="card-media">
                    <span class="card-thumb" aria-hidden="true">
                      <HistoryThumbnail src={item.thumbnail} url={item.url} eager />
                    </span>
                    <span class="card-shade" aria-hidden="true"></span>
                    <span class="card-top">
                      <span class="card-index num">
                        <span class="card-dot" aria-hidden="true"></span>
                        {String(index + 1).padStart(2, '0')}
                      </span>
                      <span class="card-quality num">{item.quality}</span>
                    </span>
                  </span>

                  <span class="card-body">
                    <span class="card-title">{item.title}</span>
                    <span class="card-foot">
                      <span class="card-meta num">
                        {item.ext} · {app.formatBytes(item.sizeBytes)} · {formatClock(item.createdAt)}
                      </span>
                      <span class="card-arrow" aria-hidden="true">
                        <Icon name="north_east" size={13} />
                      </span>
                    </span>
                  </span>
                </button>
              {/each}
            </div>

            {#if canScrollRight}
              <button
                type="button"
                class="rail-nav rail-nav--right"
                aria-label={t('hero.recentNext')}
                onclick={() => scrollRail(1)}
              >
                <Icon name="chevron_right" size={18} />
              </button>
            {/if}
          </div>
        {/if}
      </section>
    </section>
  {:else if app.parseState === 'parsing'}
    <section class="working">
      <div class="working-head">
        <span class="eyebrow">{t('parsing.eyebrow')}</span>
      </div>
      <CaptureBar compact />
      <ParsePanel />

      <!-- 结果骨架：解析要等 2~11 秒（yt-dlp 首次执行更久），空等一片白最容易
           让人以为卡死。这里先把**即将出现的那张卡片**画出来，占位条用同一套
           排版，结果一到就直接换成真数据，不闪。 -->
      <section class="skeleton sheet" aria-hidden="true">
        <span class="sk-thumb sk-shimmer"></span>
        <div class="sk-body">
          <span class="sk-line sk-line--title sk-shimmer"></span>
          <span class="sk-line sk-line--sub sk-shimmer"></span>
          <div class="sk-chips">
            <span class="sk-chip sk-shimmer"></span>
            <span class="sk-chip sk-shimmer"></span>
            <span class="sk-chip sk-shimmer"></span>
          </div>
        </div>
      </section>

      <div class="skeleton-rows" aria-hidden="true">
        {#each [0, 1, 2, 3] as row (row)}
          <div class="sk-row">
            <span class="sk-badge sk-shimmer"></span>
            <span class="sk-line sk-line--row sk-shimmer" style="width:{72 - row * 9}%"></span>
            <span class="sk-line sk-line--tail sk-shimmer"></span>
          </div>
        {/each}
      </div>
    </section>
  {:else if app.parseState === 'error'}
    <section class="working">
      <div class="working-head">
        <div class="result-nav">
          <button class="btn btn-ghost btn-sm back-btn" onclick={() => app.clearResult()}>
            <Icon name="arrow_back" size={15} />
            <span>{t('result.back')}</span>
          </button>
          <span class="eyebrow">{t('error.eyebrow')}</span>
        </div>
      </div>
      <CaptureBar compact />

      <div class="parse-error view-enter">
        <div class="error-icon">
          <Icon name="error" size={22} />
        </div>
        <div class="error-body">
          <h2>{t('error.title')}</h2>
          <p class="error-message">{app.parseError}</p>
          <p class="error-hint">
            {canOpenDouyin ? t('error.douyinBrowserHint') : app.parseErrorKind === 'platform-blocked' ? t('error.hintBlocked') : t('error.hint')}
          </p>

          {#if app.parseErrorDetail}
            <details class="error-details">
              <summary>
                <Icon name="code" size={13} />
                <span>Extractor output</span>
              </summary>
              <pre class="scroll">{app.parseErrorDetail}</pre>
            </details>
          {/if}

          <div class="error-actions">
            {#if app.parseMissingKind}
              <!-- 缺的依赖能由「运行依赖」装好：给按钮而不是只写一句话
                   （issue #107：新电脑上解析 YouTube 曾被一句「需要 Node.js」挡住） -->
              <button class="btn btn-primary" onclick={() => app.openDepsPrompt(app.parseMissingKind)}>
                <Icon name="download" size={16} />
                <span>{t('error.installDeps')}</span>
              </button>
            {/if}
            <button class="btn" class:btn-primary={!app.parseMissingKind} class:btn-ghost={!!app.parseMissingKind} onclick={() => app.parse()}>
              <Icon name="refresh" size={16} />
              <span>{t('error.retry')}</span>
            </button>
            <button class="btn btn-ghost" onclick={() => app.clearResult()}>
              <Icon name="arrow_back" size={16} />
              <span>{t('result.back')}</span>
            </button>
            {#if canOpenDouyin}
              <button class="btn btn-ghost" onclick={() => openExternal(app.url)}>
                <Icon name="open_in_new" size={16} />
                <span>{t('error.douyinBrowser')}</span>
              </button>
            {/if}
            {#if app.parseErrorKind !== 'platform-blocked'}
              <button class="btn btn-ghost" onclick={openCookieSettings}>
                <Icon name="cookie" size={16} />
                <span>{t('error.settings')}</span>
              </button>
            {/if}
          </div>
        </div>
      </div>
    </section>
  {:else if app.parseState === 'done' && app.video}
    <section class="working working--result">
      <div class="working-head">
        <div class="result-nav">
          <button class="btn btn-ghost btn-sm back-btn" onclick={() => app.clearResult()}>
            <Icon name="arrow_back" size={15} />
            <span>{t('result.back')}</span>
          </button>
          <span class="eyebrow">{t('result.eyebrow')}</span>
        </div>
      </div>
      <CaptureBar compact />
      <ParseResult />
    </section>
  {/if}
</div>

<style>
  .download-view {
    position: relative;
    min-height: 100%;
    max-width: 1000px;
    margin: 0 auto;
  }
  .working {
    max-width: 760px;
    margin: 0 auto;
    padding-top: 14px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .working--result {
    max-width: 900px;
  }
  .working-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 22px;
  }
  .result-nav {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .back-btn {
    padding: 0 9px;
  }

  /* ---------- 首屏 ---------- */
  .home {
    display: flex;
    flex-direction: column;
    gap: clamp(8px, 1.4vh, 14px);
    padding-top: 0;
  }
  .capture-block {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-bottom: 2px;
  }
  .accel-strip {
    padding: 4px 14px 6px;
    border-radius: var(--radius-control);
    border: 1px solid var(--rule);
    background: var(--paper-raised);
  }

  .link-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-deep);
    font-family: var(--font-ui);
    font-size: 11px;
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 2px;
    text-decoration-color: color-mix(in oklab, var(--accent-deep) 30%, transparent);
  }
  .link-btn:hover {
    text-decoration-color: currentColor;
  }

  /* ---------- 区块标题 ---------- */
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-bottom: 9px;
    border-bottom: 1px solid var(--rule);
    margin-bottom: 10px;
  }
  .section-title {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .section-label {
    font-family: var(--font-code);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--color-on-surface-variant);
  }
  .section-count {
    font-size: 10px;
    color: var(--color-on-surface-variant);
    opacity: 0.65;
  }

  /* ---------- 最近下载：主卡 + 列表 ---------- */
  /* ---------- 解析中：结果骨架 ---------- */
  .skeleton {
    display: flex;
    gap: 16px;
    align-items: center;
    padding: 14px;
  }
  .sk-thumb {
    width: 148px;
    height: 83px;
    flex: none;
    border-radius: var(--radius-control);
    background: var(--paper-sunk);
  }
  .sk-body {
    display: flex;
    flex-direction: column;
    gap: 9px;
    flex: 1;
    min-width: 0;
  }
  .sk-line {
    display: block;
    height: 11px;
    border-radius: 6px;
    background: var(--paper-sunk);
  }
  .sk-line--title {
    width: 62%;
    height: 15px;
  }
  .sk-line--sub {
    width: 38%;
  }
  .sk-chips {
    display: flex;
    gap: 6px;
    margin-top: 2px;
  }
  .sk-chip {
    width: 66px;
    height: 20px;
    border-radius: 999px;
    background: var(--paper-sunk);
  }
  .sk-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 11px 14px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-control);
    background: var(--paper-raised);
  }
  .sk-badge {
    width: 44px;
    height: 18px;
    flex: none;
    border-radius: 5px;
    background: var(--paper-sunk);
  }
  .sk-line--row {
    height: 10px;
  }
  .sk-line--tail {
    width: 52px;
    height: 10px;
    margin-left: auto;
    flex: none;
  }
  .skeleton-rows {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  /* 微光：只在 `prefers-reduced-motion: no-preference` 下跑，尊重系统设置 */
  .sk-shimmer {
    position: relative;
    overflow: hidden;
  }
  @media (prefers-reduced-motion: no-preference) {
    .sk-shimmer::after {
      content: '';
      position: absolute;
      inset: 0;
      background: linear-gradient(
        100deg,
        transparent 20%,
        color-mix(in oklab, var(--paper-raised) 78%, transparent) 50%,
        transparent 80%
      );
      transform: translateX(-100%);
      animation: sk-sweep 1.5s var(--ease-out) infinite;
    }
  }
  @keyframes sk-sweep {
    to {
      transform: translateX(100%);
    }
  }

  /* 「最近下载」吃掉余下的纵向空间：主卡 + 精工卡片队列 */
  .recent {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .recent-empty {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 18px 20px;
    border-radius: var(--radius-card);
    border: 1px dashed var(--rule-strong);
    background: color-mix(in oklab, var(--paper-sunk) 55%, transparent);
    color: var(--color-on-surface-variant);
  }
  .recent-empty-icon {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-control);
    background: var(--paper-raised);
    border: 1px solid var(--rule);
    color: var(--accent-deep);
    flex: none;
  }
  .recent-empty-copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .recent-empty-copy strong {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
  }
  .recent-empty-copy span {
    font-size: 11.5px;
    color: var(--color-on-surface-variant);
  }

  .recent-rail-wrap {
    position: relative;
    display: flex;
    align-items: stretch;
    min-height: 0;
  }
  .recent-rail {
    display: flex;
    flex-direction: row;
    gap: 12px;
    width: 100%;
    padding: 4px 2px 8px;
    overflow-x: auto;
    overflow-y: hidden;
    scroll-snap-type: x proximity;
    scrollbar-width: none;
    cursor: grab;
  }
  .recent-rail::-webkit-scrollbar {
    display: none;
  }
  .recent-rail.is-dragging {
    cursor: grabbing;
    scroll-snap-type: none;
  }

  .rail-nav {
    position: absolute;
    top: 50%;
    z-index: 4;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 1px solid var(--rule-strong);
    background: var(--paper-raised);
    color: var(--ink);
    box-shadow: var(--shadow-lift);
    transform: translateY(-50%);
    transition:
      border-color var(--dur-fast) var(--ease-out),
      color var(--dur-fast) var(--ease-out),
      transform var(--dur-fast) var(--ease-out);
  }
  .rail-nav--left {
    left: -10px;
  }
  .rail-nav--right {
    right: -10px;
  }
  .rail-nav:hover {
    border-color: color-mix(in oklab, var(--accent-deep) 55%, var(--rule-strong));
    color: var(--accent-deep);
    transform: translateY(-50%) scale(1.06);
  }

  .recent-card {
    flex: 0 0 clamp(218px, 30%, 268px);
    scroll-snap-align: start;
    display: flex;
    flex-direction: column;
    padding: 0;
    border-radius: var(--radius-card);
    border: 1px solid var(--rule);
    background: var(--paper-raised);
    box-shadow: var(--shadow-sheet);
    overflow: hidden;
    text-align: left;
    transition:
      border-color var(--dur-base) var(--ease-out),
      box-shadow var(--dur-base) var(--ease-out),
      transform var(--dur-base) var(--ease-out);
  }
  .recent-card:hover {
    border-color: color-mix(in oklab, var(--accent-deep) 45%, var(--rule));
    box-shadow: var(--shadow-lift);
    transform: translateY(-2px);
  }

  .card-media {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 9;
    background: var(--paper-sunk);
    overflow: hidden;
  }
  .card-thumb {
    position: absolute;
    inset: 0;
    display: block;
    transition: transform 380ms var(--ease-out);
  }
  .recent-card:hover .card-thumb {
    transform: scale(1.045);
  }
  .card-shade {
    position: absolute;
    inset: 0;
    pointer-events: none;
    background: linear-gradient(
      to bottom,
      color-mix(in oklab, var(--panel-dark) 44%, transparent) 0%,
      transparent 48%,
      color-mix(in oklab, var(--panel-dark) 26%, transparent) 100%
    );
  }
  .card-top {
    position: absolute;
    top: 8px;
    left: 8px;
    right: 8px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    pointer-events: none;
  }
  .card-index {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: 5px;
    background: color-mix(in oklab, var(--panel-dark) 74%, transparent);
    border: 1px solid color-mix(in oklab, var(--panel-dark-fg) 14%, transparent);
    color: var(--panel-dark-fg);
    font-size: 9.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
  }
  .card-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
  }
  .card-quality {
    padding: 2px 6px;
    border-radius: 5px;
    background: color-mix(in oklab, var(--panel-dark) 74%, transparent);
    border: 1px solid color-mix(in oklab, var(--panel-dark-fg) 14%, transparent);
    color: var(--panel-dark-fg);
    font-size: 9.5px;
    font-weight: 600;
  }

  .card-body {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 6px;
    flex: 1;
    padding: 9px 11px 10px;
    min-width: 0;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    line-height: 1.35;
    color: var(--ink);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .card-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
  }
  .card-meta {
    font-size: 10px;
    color: var(--color-on-surface-variant);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .card-arrow {
    display: grid;
    place-items: center;
    flex: none;
    color: var(--color-on-surface-variant);
    opacity: 0.45;
    transition:
      opacity var(--dur-fast) var(--ease-out),
      color var(--dur-fast) var(--ease-out),
      transform var(--dur-fast) var(--ease-out);
  }
  .recent-card:hover .card-arrow {
    opacity: 1;
    color: var(--accent-deep);
    transform: translate(1px, -1px);
  }

  /* ---------- 拖放区 ---------- */
  .drop-overlay {
    position: absolute;
    inset: 0;
    z-index: 20;
    display: grid;
    place-items: center;
    border: 1px dashed color-mix(in oklab, var(--accent-deep) 48%, transparent);
    border-radius: 12px;
    background: color-mix(in oklab, var(--paper) 88%, transparent);
  }
  .drop-frame {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 7px;
    padding: 26px 42px;
    border: 1px dashed color-mix(in oklab, var(--accent-deep) 35%, transparent);
    border-radius: 10px;
    background: var(--paper-raised);
    box-shadow: var(--shadow-sheet);
  }
  .drop-frame :global(.msi) {
    color: var(--accent-deep);
  }
  .drop-frame strong {
    font-family: var(--font-display);
    font-size: 15px;
    letter-spacing: -0.02em;
    color: var(--ink-strong);
  }
  .drop-frame span {
    font-size: 11.5px;
    color: var(--color-on-surface-variant);
  }

  /* ---------- 解析失败 ---------- */
  .parse-error {
    display: flex;
    gap: 14px;
    padding: 20px;
    border: 1px solid color-mix(in oklab, var(--danger) 26%, transparent);
    border-radius: 10px;
    background: color-mix(in oklab, var(--danger) 4%, var(--paper-raised));
  }
  .error-icon {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    flex: none;
    border-radius: 8px;
    background: color-mix(in oklab, var(--danger) 10%, transparent);
    color: var(--danger);
  }
  .error-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .error-body h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 17px;
    font-weight: 700;
    letter-spacing: -0.02em;
    color: var(--ink-strong);
  }
  .error-message {
    margin: 0;
    font-size: 12px;
    color: var(--danger);
  }
  .error-hint {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.65;
    color: var(--color-on-surface-variant);
  }
  .error-details {
    font-size: 11px;
    color: var(--color-on-surface-variant);
  }
  .error-details summary {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    cursor: pointer;
    color: var(--color-on-surface-variant);
  }
  .error-details pre {
    margin: 8px 0 0;
    padding: 10px 12px;
    max-height: 120px;
    overflow: auto;
    border-radius: 6px;
    border: 1px solid var(--rule);
    background: var(--paper-deep);
    font-family: var(--font-code);
    font-size: 10px;
    line-height: 1.6;
    white-space: pre-wrap;
    word-break: break-all;
  }
  .error-actions {
    display: flex;
    gap: 8px;
    margin-top: 4px;
  }

  /* 桌面最小窗口 1000×700：首页必须一屏看完 */
  @media (max-height: 820px) and (min-width: 821px) {
    .home {
      gap: 7px;
    }
    .capture-block {
      gap: 6px;
    }
    .section-head {
      padding-bottom: 6px;
      margin-bottom: 8px;
    }
    .recent-card {
      flex: 0 0 clamp(196px, 27%, 242px);
    }
    .card-body {
      padding: 7px 9px 8px;
      gap: 4px;
    }
    .card-title {
      font-size: 11.5px;
    }
  }

  @media (max-width: 760px) {
    .recent-card {
      flex: 0 0 74%;
    }
    .rail-nav {
      display: none;
    }
  }
</style>
