<script lang="ts">
  import type { Snippet } from 'svelte'
  import Icon from './Icon.svelte'
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import { readClipboard } from '../lib/backend'
  import { clipboardURLInput, extractUrl } from '../lib/url'

  let {
    compact = false,
    footer,
  }: { compact?: boolean; footer?: Snippet } = $props()

  let inputEl = $state<HTMLInputElement | null>(null)
  let pasting = $state(false)

  /**
   * 粘贴。
   *
   * **走 Go 侧读剪贴板**，不用 `navigator.clipboard`。
   *
   * 早先用的是后者，而 WebView 里读剪贴板要权限：macOS 上点「粘贴」
   * 会先弹一个系统授权对话框（"允许 DownVid 访问剪贴板？"），
   * 用户得再点一次「允许」才真的粘贴 —— 体验上就是「这个按钮没用，
   * 只是冒出一个菜单」。
   *
   * 桌面程序读本机剪贴板不需要授权，`pbpaste` / `Get-Clipboard` /
   * `wl-paste` 一条命令搞定。
   */
  async function paste(): Promise<void> {
    if (pasting) return
    pasting = true
    try {
      const res = await readClipboard()
      const text = clipboardURLInput(res.text)
      if (text) {
        app.url = text
        inputEl?.focus()
        return
      }
      // **不要填假数据**——那会让用户以为粘贴成功了，然后解析一个不存在的视频。
      // 空剪贴板与读取失败要分开提示：前者用户自己知道怎么处理，
      // 后者需要告诉他为什么（比如 Linux 上没装 wl-paste/xclip）。
      app.toast(res.error || t('toast.clipboardEmpty'), 'error')
    } finally {
      pasting = false
    }
  }

  function onpaste(event: ClipboardEvent): void {
    const text = event.clipboardData?.getData('text/plain')
    if (!text) return
    const url = extractUrl(text)
    if (!url || url === text) return
    event.preventDefault()
    app.url = url
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault()
      app.parse()
    }
  }
</script>

<form
  class="capture"
  class:capture--compact={compact}
  onsubmit={(event) => {
    event.preventDefault()
    app.parse()
  }}
>
  <div class="capture-row">
    <span class="capture-icon">
      <Icon name="link" size={compact ? 18 : 20} />
    </span>

    <input
      bind:this={inputEl}
      class="capture-input"
      value={app.url}
      oninput={(event) => (app.url = (event.target as HTMLInputElement).value)}
      onkeydown={onkeydown}
      {onpaste}
      placeholder={t('capture.placeholder')}
      aria-label={t('capture.url')}
      spellcheck="false"
      autocomplete="off"
    />

    <div class="capture-actions">
      {#if !compact}
        <button type="button" class="btn btn-quiet btn-sm capture-paste" onclick={paste} disabled={pasting}>
          <Icon name="content_paste" size={15} />
          <span>{t('capture.paste')}</span>
        </button>
      {/if}
      <button type="submit" class="btn btn-primary" class:btn-lg={!compact} disabled={app.parseState === 'parsing'}>
        {#if app.parseState === 'parsing'}
          <Icon name="progress_activity" size={16} class="spin" />
        {:else}
          <Icon name="bolt" size={16} />
        {/if}
        <span>{app.parseState === 'parsing' ? t('capture.parsing') : t('capture.parse')}</span>
      </button>
    </div>
  </div>

  {#if footer}
    <div class="capture-foot">{@render footer()}</div>
  {/if}
</form>

<style>
  .capture {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 0;
    padding: 0;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-panel);
    background: var(--paper-raised);
    box-shadow: var(--shadow-lift);
    transition:
      border-color var(--dur-base) var(--ease-out),
      box-shadow var(--dur-base) var(--ease-out);
  }
  .capture-row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 64px;
    min-width: 0;
    padding: 0 12px 0 18px;
  }
  .capture-foot {
    padding: 0 8px 2px 14px;
    border-top: 1px solid var(--rule-soft);
  }
  .capture:focus-within {
    border-color: color-mix(in oklab, var(--accent-deep) 55%, transparent);
    box-shadow:
      0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent),
      var(--shadow-lift);
  }
  .capture--compact .capture-row {
    height: 48px;
    padding-left: 14px;
  }
  .capture--compact {
    border-color: var(--rule);
    box-shadow: none;
    border-radius: var(--radius-control);
  }

  .capture-icon {
    display: grid;
    place-items: center;
    color: var(--accent-deep);
    flex: none;
  }

  .capture-input {
    flex: 1;
    min-width: 0;
    height: 100%;
    border: 0;
    background: transparent;
    color: var(--ink-strong);
    font-family: var(--font-code);
    font-size: 13px;
    letter-spacing: -0.01em;
  }
  .capture-input::placeholder {
    color: color-mix(in oklab, var(--color-on-surface-variant) 68%, transparent);
    font-family: var(--font-ui);
    font-size: 14px;
    letter-spacing: 0;
  }
  .capture-input:focus {
    outline: none;
  }

  .capture-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .capture-paste {
    color: var(--color-on-surface-variant);
  }

  .btn-lg {
    height: 44px;
    padding: 0 20px;
    font-size: 13.5px;
  }

  @media (max-width: 720px) {
    .capture-paste {
      display: none;
    }
  }
</style>
