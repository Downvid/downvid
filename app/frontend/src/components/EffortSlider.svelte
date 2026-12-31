<script lang="ts">
  /**
   * 下载加速滑块（离散四档，取值来自 CONNECTION_STOPS：4/8/12/16）。
   * 指针动力学交互沿用 ~/project/gqy 的滑块；配色收敛到单一强调色（琥珀），
   * 不再按档位换色——同屏出现第二套强调色会和主操作抢注意力。
   */
  import { untrack } from 'svelte'
  import { CONNECTION_STOPS, nearestConnectionStop } from '../lib/constants'
  import { t } from '../lib/i18n.svelte'

  interface Props {
    value: number
    onchange: (value: number) => void
    label?: string
    compact?: boolean
  }

  let { value, onchange, label = '', compact = false }: Props = $props()

  const STOPS = CONNECTION_STOPS // [4, 8, 12, 16]
  const MAX_INDEX = STOPS.length - 1

  // 名称里的数字**必须**来自 STOPS：曾经写死 4/8/16/32，
  // 而实际连接数是 4/8/12/16，最后两档一直显示错的值。
  const STOP_KEYS = [
    'settings.effortLight',
    'settings.effortBalanced',
    'settings.effortFast',
    'settings.effortAggressive',
  ] as const

  const STOP_DESC_KEYS = [
    'settings.effortLightHint',
    'settings.effortBalancedHint',
    'settings.effortFastHint',
    'settings.effortAggressiveHint',
  ] as const

  function stopName(index: number): string {
    const suffix = index === 1 ? ` · ${t('settings.recommended')}` : ''
    return `${t(STOP_KEYS[index] ?? STOP_KEYS[0])} (${STOPS[index] ?? STOPS[0]}${suffix})`
  }

  let trackEl = $state<HTMLElement | null>(null)
  let matrixEl = $state<HTMLElement | null>(null)
  let pressed = $state(false)
  let dragging = $state(false)

  const initialIndex = untrack(() => Math.max(0, STOPS.indexOf(nearestConnectionStop(value))))
  let selected = $state(initialIndex)
  let live = $state(initialIndex)

  // 外部 value 响应
  let lastExternal = $state(untrack(() => value))
  $effect.pre(() => {
    if (value !== lastExternal) {
      lastExternal = value
      const target = Math.max(0, STOPS.indexOf(nearestConnectionStop(value)))
      if (target !== selected && !pressed) {
        selected = target
        live = target
      }
    }
  })

  // 文字切换过渡
  let prevValueText = $state('')
  let ghostText = $state('')

  const activeIndex = $derived(pressed ? live : selected)
  const currentName = $derived(stopName(activeIndex))
  const currentDesc = $derived(t(STOP_DESC_KEYS[activeIndex] ?? STOP_DESC_KEYS[0]))
  const isApex = $derived(activeIndex === MAX_INDEX)

  $effect(() => {
    const next = currentName
    if (prevValueText && prevValueText !== next) {
      ghostText = prevValueText
    }
    prevValueText = next
  })

  // 极速 Apex 矩阵粒子效果
  let matrixWidth = 0
  function buildMatrix() {
    if (!matrixEl || !trackEl) return
    const w = trackEl.clientWidth
    if (!w || w === matrixWidth) return
    matrixWidth = w
    const block = 4
    const gap = 1
    const cols = Math.max(1, Math.floor((w + gap) / (block + gap)))
    matrixEl.style.gridTemplateColumns = `repeat(${cols}, ${block}px)`
    matrixEl.style.gridAutoRows = `${block}px`
    matrixEl.style.gap = `${gap}px`
    let html = ''
    for (let r = 0; r < 5; r += 1) {
      for (let c = 0; c < cols; c += 1) {
        const fx = cols < 2 ? 1 : c / (cols - 1)
        let fade = 1
        if (fx <= 0.05) fade = 0
        else if (fx < 0.78) {
          const t = (fx - 0.05) / 0.73
          fade = t * t * (3 - 2 * t)
        }
        const delay = (-Math.random() * 2.6).toFixed(2)
        html += `<i class="effort-cell" style="opacity:${fade.toFixed(2)};animation-delay:${delay}s"></i>`
      }
    }
    matrixEl.innerHTML = html
  }

  $effect(() => {
    if (isApex) {
      buildMatrix()
    }
  })

  function commit(index: number) {
    selected = Math.max(0, Math.min(MAX_INDEX, index))
    live = selected
    const nextVal = STOPS[selected]
    if (nextVal !== value) {
      lastExternal = nextVal
      onchange(nextVal)
    }
  }

  function travelFor(clientX: number): number {
    if (!trackEl) return 0
    const rect = trackEl.getBoundingClientRect()
    const s = Math.max(0, rect.width - 18)
    const raw = Math.max(0, Math.min(s, clientX - rect.left - 9))
    if (MAX_INDEX < 1 || !s) return raw
    const seg = s / MAX_INDEX
    if (!seg) return raw
    const i = Math.min(MAX_INDEX - 1, Math.floor(raw / seg))
    const t = (raw - i * seg) / seg
    return (i + t - (0.8 * Math.sin(2 * Math.PI * t)) / (2 * Math.PI)) * seg
  }

  function nearest(x: number): number {
    if (!trackEl) return 0
    const s = Math.max(0, trackEl.clientWidth - 18)
    if (MAX_INDEX < 1 || !s) return 0
    return Math.max(0, Math.min(MAX_INDEX, Math.round((x / s) * MAX_INDEX)))
  }

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0 || !trackEl) return
    pressed = true
    dragging = false
    try {
      trackEl.setPointerCapture(e.pointerId)
    } catch {}
    live = nearest(travelFor(e.clientX))
  }

  function onPointerMove(e: PointerEvent) {
    if (!pressed) return
    dragging = true
    live = nearest(travelFor(e.clientX))
  }

  function onPointerUp(e: PointerEvent) {
    if (!pressed) return
    if (dragging) {
      live = nearest(travelFor(e.clientX))
    }
    commit(live)
    pressed = false
    dragging = false
    try {
      trackEl?.releasePointerCapture(e.pointerId)
    } catch {}
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') {
      e.preventDefault()
      commit(selected - 1)
    } else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') {
      e.preventDefault()
      commit(selected + 1)
    } else if (e.key === 'Home') {
      e.preventDefault()
      commit(0)
    } else if (e.key === 'End') {
      e.preventDefault()
      commit(MAX_INDEX)
    }
  }
</script>

<div
  class="effort"
  class:is-compact={compact}
  class:is-apex={isApex}
  data-stop={activeIndex}
  data-active={pressed ? '' : undefined}
>
  <div class="effort-head">
    <span class="effort-label">{label || t('settings.accel')}</span>
    <span class="effort-value-wrap">
      {#key currentName}
        <span class="effort-value">{currentName}</span>
      {/key}
      {#if ghostText}
        {#key ghostText}
          <span class="effort-ghost" aria-hidden="true">{ghostText}</span>
        {/key}
      {/if}
    </span>
  </div>

  {#if !compact}
    <div class="effort-ends">
      {#each STOPS as stop, i (stop)}
        <span>{t(STOP_KEYS[i])} ({stop})</span>
      {/each}
    </div>
  {/if}

  <div
    bind:this={trackEl}
    class="effort-track"
    role="slider"
    tabindex="0"
    aria-label={label || t('settings.accel')}
    aria-valuemin={0}
    aria-valuemax={MAX_INDEX}
    aria-valuenow={activeIndex}
    aria-valuetext={currentName}
    data-dragging={dragging ? '' : undefined}
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onkeydown={onKeyDown}
  >
    <!-- 背景流光与填充条（纯 CSS 计算，零尺寸坍缩） -->
    <div
      class="effort-fill"
      style="width: calc({activeIndex} * (100% - 18px) / {MAX_INDEX} + 18px)"
    >
      <span class="fill-shimmer" aria-hidden="true"></span>
    </div>

    <!-- 刻度点 -->
    <div class="effort-ticks">
      {#each STOPS as _, i}
        <i
          class="effort-tick"
          class:is-active={i === activeIndex}
          class:is-passed={i <= activeIndex}
          style="left: calc({i} * (100% - 18px) / {MAX_INDEX} + 9px)"
        ></i>
      {/each}
    </div>

    <!-- 最高档 Apex 矩阵 -->
    <div bind:this={matrixEl} class="effort-matrix" aria-hidden="true"></div>

    <!-- 滑块旋钮 -->
    <div
      class="effort-knob"
      style="left: calc({activeIndex} * (100% - 18px) / {MAX_INDEX})"
    >
      <span class="knob-core"></span>
    </div>
  </div>

  {#if compact}
    <!-- 紧凑模式不显示档位名称，但四个停靠点必须有数字刻度，
         否则只知道「能拖」，不知道拖到哪。 -->
    <div class="effort-scale num" aria-hidden="true">
      {#each STOPS as stop (stop)}
        <span>{stop}</span>
      {/each}
    </div>
  {/if}

  {#if !compact}
    <p class="effort-desc">{currentDesc}</p>
  {/if}
</div>

<style>
  .effort {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 12px 10px;
    user-select: none;
    border-radius: var(--radius-panel, 12px);
    background: var(--paper-raised);
    border: 1px solid var(--rule, rgba(0, 0, 0, 0.08));
    width: 100%;
    max-width: 520px;
    transition:
      border-color 0.22s ease,
      box-shadow 0.22s ease,
      background 0.22s ease;
  }
  .effort.is-compact {
    padding: 9px 0 5px;
    background: transparent;
    border: none;
    border-radius: 0;
    max-width: none;
    gap: 0;
  }
  .effort.is-compact .effort-head {
    gap: 7px;
  }
  .effort.is-compact .effort-label {
    font-size: 11px;
  }
  .effort.is-compact .effort-value {
    font-size: 11.5px;
  }
  .effort.is-compact .effort-track {
    margin-top: 6px;
    height: 24px;
  }
  .effort.is-compact .effort-track::before,
  .effort.is-compact .effort-fill {
    height: 18px;
    margin-top: -9px;
    border-radius: 6px;
  }
  .effort.is-compact .effort-knob {
    width: 16px;
    height: 22px;
    margin-top: -11px;
    border-radius: 5px;
  }
  .effort.is-compact .effort-matrix {
    height: 18px;
    margin-top: -9px;
  }
  .effort.is-compact .effort-scale {
    padding: 3px 9px 0;
  }
  .effort-scale {
    display: flex;
    justify-content: space-between;
    height: 12px;
    font-size: 9px;
    line-height: 12px;
    color: var(--color-on-surface-variant);
    opacity: 0.7;
  }
  .effort-head {
    display: flex;
    align-items: baseline;
    gap: 8px;
    position: relative;
    min-width: 0;
  }
  .effort-label {
    flex: none;
    font-size: 12px;
    line-height: 16px;
    font-weight: 500;
    color: var(--color-on-surface-variant);
    letter-spacing: 0.02em;
  }
  .effort-value-wrap {
    position: relative;
    min-width: 0;
    flex: 0 1 auto;
    display: inline-flex;
  }
  .effort-value {
    font-size: 13px;
    line-height: 16px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    transition: color 0.22s ease;
    animation: effortSwapIn 0.22s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .effort-ghost {
    position: absolute;
    left: 0;
    top: 0;
    font-size: 13px;
    line-height: 16px;
    font-weight: 600;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    animation: effortSwapOut 0.22s cubic-bezier(0.2, 0.7, 0.2, 1) forwards;
  }

  /* 四档分色与渐进动效：全部基于语义 token 派生，自动适配明暗主题 */
  .effort {
    --effort-c: var(--accent);
    --effort-c-deep: var(--accent-deep);
  }
  .effort[data-stop='0'] {
    --effort-c: var(--color-secondary);
    --effort-c-deep: var(--color-secondary-dim);
  }
  .effort[data-stop='1'] {
    --effort-c: var(--success);
    --effort-c-deep: color-mix(in oklab, var(--success) 76%, var(--ink-strong));
  }
  .effort[data-stop='2'] {
    --effort-c: var(--accent);
    --effort-c-deep: var(--accent-deep);
  }
  .effort[data-stop='3'] {
    --effort-c: color-mix(in oklab, var(--danger) 70%, var(--accent));
    --effort-c-deep: var(--danger);
  }

  .effort .effort-value {
    color: var(--effort-c-deep);
  }

  @keyframes effortSwapIn {
    from {
      opacity: 0;
      filter: blur(4px);
      transform: translateY(5px);
    }
    to {
      opacity: 1;
      filter: blur(0);
      transform: translateY(0);
    }
  }
  @keyframes effortSwapOut {
    from {
      opacity: 1;
      filter: blur(0);
      transform: translateY(0);
    }
    to {
      opacity: 0;
      filter: blur(4px);
      transform: translateY(-5px);
    }
  }

  .effort-ends {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 10.5px;
    line-height: 14px;
    color: var(--color-on-surface-variant);
    margin-top: 1px;
    padding: 0 2px;
  }

  /* 轨道基础样式 */
  .effort-track {
    position: relative;
    height: 30px;
    margin-top: 2px;
    cursor: pointer;
    touch-action: none;
    outline: none;
  }
  .effort-track::before {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    height: 24px;
    margin-top: -12px;
    border-radius: 8px;
    background: var(--paper-sunk, rgba(20, 20, 19, 0.07));
    transition: background 0.2s ease;
  }
  .effort-track:focus-visible::before {
    box-shadow: 0 0 0 2px var(--accent-deep);
  }

  /* 填充条（按档位渲染渐变光效） */
  .effort-fill {
    position: absolute;
    left: 0;
    top: 50%;
    height: 24px;
    margin-top: -12px;
    border-radius: 8px;
    overflow: hidden;
    pointer-events: none;
    transition:
      width 0.24s cubic-bezier(0.2, 0.7, 0.2, 1),
      background 0.24s ease,
      box-shadow 0.24s ease,
      opacity 0.2s ease;
  }

  .effort .effort-fill {
    background: linear-gradient(
      90deg,
      color-mix(in oklab, var(--effort-c) 34%, transparent),
      color-mix(in oklab, var(--effort-c) 84%, transparent)
    );
    box-shadow: 0 0 12px color-mix(in oklab, var(--effort-c-deep) 22%, transparent);
  }

  /* 分档差异化动效：轻量缓呼吸 -> 平衡匀速流光 -> 疾速双倍脉冲 -> 极速矩阵闪烁 */
  .fill-shimmer {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      color-mix(in oklab, var(--panel-dark-fg) 26%, transparent) 50%,
      transparent 100%
    );
    background-size: 200% 100%;
    pointer-events: none;
  }
  .effort[data-stop='0'] .fill-shimmer {
    opacity: 0.45;
  }
  /* 无限动效只在**按住拖动**时跑，松手即静止。
     整条动画一直开着的话 WKWebView 会持续重绘（background-position / box-shadow
     动画都在主线程 paint），窗口空闲时也能吃掉一成多的 CPU——实测过。 */
  @media (prefers-reduced-motion: no-preference) {
    .effort[data-active][data-stop='0'] .fill-shimmer {
      animation: fillBreath 3.6s ease-in-out infinite;
    }
    .effort[data-active][data-stop='1'] .fill-shimmer {
      animation: fillShimmer 2.5s linear infinite;
    }
    .effort[data-stop='2'] .fill-shimmer {
      background: linear-gradient(
        105deg,
        transparent 10%,
        color-mix(in oklab, var(--panel-dark-fg) 40%, transparent) 50%,
        transparent 90%
      );
      background-size: 200% 100%;
    }
    .effort[data-active][data-stop='2'] .fill-shimmer {
      animation: fillShimmer 1.25s linear infinite;
    }
    .effort[data-active][data-stop='2'] .effort-fill {
      animation: fillPulse 1.6s ease-in-out infinite;
    }
  }
  @keyframes fillBreath {
    0%, 100% {
      opacity: 0.25;
    }
    50% {
      opacity: 0.65;
    }
  }
  @keyframes fillPulse {
    0%, 100% {
      box-shadow: 0 0 10px color-mix(in oklab, var(--effort-c-deep) 20%, transparent);
    }
    50% {
      box-shadow: 0 0 16px color-mix(in oklab, var(--effort-c) 45%, transparent);
    }
  }
  @keyframes fillShimmer {
    0% {
      background-position: -200% 0;
    }
    100% {
      background-position: 200% 0;
    }
  }

  /* 刻度点 */
  .effort-ticks {
    position: absolute;
    inset: 0;
    pointer-events: none;
    transition: opacity 0.2s;
  }
  .effort-tick {
    position: absolute;
    top: 50%;
    width: 4px;
    height: 4px;
    margin-top: -2px;
    transform: translateX(-50%);
    border-radius: 50%;
    background: var(--ink-faint, rgba(20, 20, 19, 0.22));
    transition:
      background 0.2s ease,
      transform 0.2s ease,
      box-shadow 0.2s ease;
  }
  .effort-tick.is-passed {
    background: color-mix(in oklab, var(--accent-ink) 55%, transparent);
  }
  .effort-tick.is-active {
    background: var(--accent-ink);
    transform: translateX(-50%) scale(1.3);
  }

  /* 旋钮 (Knob) */
  .effort-knob {
    position: absolute;
    top: 50%;
    width: 18px;
    height: 28px;
    margin-top: -14px;
    border-radius: 6px;
    background: var(--paper-raised);
    box-shadow:
      0 1px 3px rgba(20, 20, 19, 0.25),
      0 0 0 1px rgba(20, 20, 19, 0.08);
    transition:
      left 0.24s cubic-bezier(0.2, 0.7, 0.2, 1),
      transform 0.15s ease,
      box-shadow 0.22s ease,
      background 0.22s ease;
    pointer-events: none;
    display: grid;
    place-items: center;
  }

  .knob-core {
    width: 4px;
    height: 10px;
    border-radius: 2px;
    background: var(--effort-c-deep);
    transition: background 0.22s ease;
  }

  .effort .effort-knob {
    box-shadow:
      0 1px 4px color-mix(in oklab, var(--ink-strong) 22%, transparent),
      0 0 0 1px color-mix(in oklab, var(--ink-strong) 8%, transparent),
      0 0 10px color-mix(in oklab, var(--effort-c-deep) 32%, transparent);
  }

  .effort-track[data-dragging] .effort-knob,
  .effort-track[data-dragging] .effort-fill {
    transition: none;
  }
  .effort-track[data-dragging] .effort-knob {
    transform: scale(1.08, 1.04);
    box-shadow:
      0 3px 12px rgba(20, 20, 19, 0.35),
      0 0 0 1px rgba(20, 20, 19, 0.1);
  }

  /* 最高档 Apex 矩阵特效 */
  .effort-matrix {
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    height: 24px;
    margin-top: -12px;
    border-radius: 8px;
    overflow: hidden;
    display: none;
    padding: 1px;
    box-sizing: border-box;
    pointer-events: none;
  }
  .effort.is-apex .effort-matrix {
    display: grid;
  }
  .effort.is-apex .effort-fill,
  .effort.is-apex .effort-ticks {
    opacity: 0;
  }
  :global(.effort-cell) {
    background: var(--effort-c);
    border-radius: 1px;
  }
  @media (prefers-reduced-motion: no-preference) {
    .effort[data-active].is-apex :global(.effort-cell) {
      animation: effortFlash 1.8s infinite ease-in-out;
    }
  }
  @keyframes effortFlash {
    0%, 14% {
      background: var(--effort-c);
    }
    22%, 38% {
      background: color-mix(in oklab, var(--accent) 75%, var(--paper-raised));
    }
    52%, 64% {
      background: color-mix(in oklab, var(--effort-c) 28%, var(--paper-raised));
    }
    100% {
      background: var(--effort-c);
    }
  }
  .effort.is-apex .effort-knob {
    background: color-mix(in oklab, var(--effort-c) 22%, var(--paper-raised));
    box-shadow:
      0 0 14px color-mix(in oklab, var(--effort-c) 82%, transparent),
      0 0 0 1px color-mix(in oklab, var(--effort-c) 46%, transparent);
  }
  .effort.is-apex .knob-core {
    background: var(--effort-c-deep);
  }

  .effort-desc {
    margin: 4px 2px 0;
    font-size: 11px;
    line-height: 1.5;
    color: var(--color-on-surface-variant);
    min-height: 1.5em;
  }
</style>
