<script module lang="ts">
  const visibility = new WeakMap<Element, (visible: boolean) => void>()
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
</script>

<script lang="ts">
  let { src, eager = false }: { src: string; eager?: boolean } = $props()
  let failedSrc = $state('')
  let visible = $state(false)

  function watch(node: HTMLElement) {
    if (eager) return
    return { destroy: observe(node, (inView) => { visible = inView }) }
  }
</script>

<span use:watch>
  <!-- WebKit 可能提前加载整张列表；离开视口时移除节点，释放解码结果的引用。 -->
  {#if (eager || visible) && src && src !== failedSrc}
    <img src={src} alt="" loading={eager ? 'eager' : 'lazy'} decoding="async" onerror={() => (failedSrc = src)} />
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
</style>
