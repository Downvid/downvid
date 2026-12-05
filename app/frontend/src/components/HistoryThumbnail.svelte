<script module lang="ts">
  import { fetchImage, readHistoryPreview } from '../lib/backend'

  const visibility = new WeakMap<Element, (visible: boolean) => void>()
  const dataUrlCache = new Map<string, string>()
  let observer: IntersectionObserver | undefined

  function observe(node: HTMLElement, update: (visible: boolean) => void): () => void {
    if (typeof IntersectionObserver === 'undefined') {
      update(true)
      return () => {}
    }
    observer ??= new IntersectionObserver((entries) => {
      for (const entry of entries) visibility.get(entry.target)?.(entry.isIntersecting)
    })
    visibility.set(node, update)
    observer.observe(node)
    return () => {
      visibility.delete(node)
      observer?.unobserve(node)
    }
  }

  function refererFromUrl(url: string): string {
    if (!url) return ''
    try {
      return `${new URL(url).origin}/`
    } catch {
      return ''
    }
  }
</script>

<script lang="ts">
  let {
    src,
    url = '',
    eager = false,
  }: { src: string; url?: string; eager?: boolean } = $props()

  let failedSrc = $state('')
  let resolved = $state<{ forSrc: string; dataUrl: string }>({ forSrc: '', dataUrl: '' })
  let fetchingFor = $state('')
  let visible = $state(false)

  const displaySrc = $derived.by(() => {
    if (!src) return ''
    if (resolved.forSrc === src && resolved.dataUrl) return resolved.dataUrl
    const cached = dataUrlCache.get(src)
    if (cached) return cached
    return src
  })

  function watch(node: HTMLElement) {
    if (eager) return
    return { destroy: observe(node, (inView) => { visible = inView }) }
  }

  async function onImgError(): Promise<void> {
    const current = src
    if (!current) return
    if (fetchingFor === current || resolved.forSrc === current) {
      if (src === current) failedSrc = current
      return
    }
    // 1. 本地预览缓存路径在开发模式下可能被 Vite 拦截成 404，改为通过 Go 绑定直接读取 data URL
    if (current.startsWith('/_downvid/history-preview/')) {
      fetchingFor = current
      const dataUrl = await readHistoryPreview(current)
      if (dataUrl) {
        dataUrlCache.set(current, dataUrl)
        if (src === current) resolved = { forSrc: current, dataUrl }
        return
      }
    }
    // 2. 防盗链或需代理的远程封面（如 B 站 / 抖音 / YouTube），改由 Go 主进程带 Referer/代理代抓
    if (/^https?:\/\//i.test(current)) {
      fetchingFor = current
      const dataUrl = await fetchImage(current, refererFromUrl(url))
      if (dataUrl) {
        dataUrlCache.set(current, dataUrl)
        if (src === current) resolved = { forSrc: current, dataUrl }
        return
      }
    }
    if (src === current) failedSrc = current
  }
</script>

<span use:watch>
  <!-- WebKit 可能提前加载整张列表；离开视口时移除节点，释放解码结果的引用。 -->
  {#if (eager || visible) && displaySrc && src !== failedSrc}
    <img src={displaySrc} alt="" loading={eager ? 'eager' : 'lazy'} decoding="async" onerror={onImgError} />
  {:else}
    <!-- 无封面 / 加载失败：细斜纹占位。没有它时浅色卡片会读成「图没加载出来」。 -->
    <span class="ph"></span>
  {/if}
</span>

<style>
  span,
  img {
    display: block;
    width: 100%;
    height: 100%;
  }
  img {
    object-fit: cover;
    pointer-events: none;
  }
  .ph {
    background-color: var(--paper-sunk);
    background-image: repeating-linear-gradient(
      135deg,
      color-mix(in oklab, var(--color-on-surface) 7%, transparent) 0 1px,
      transparent 1px 7px
    );
  }
</style>
