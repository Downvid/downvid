<script lang="ts">
  import { fly } from 'svelte/transition'
  import Icon from './Icon.svelte'
  import { app } from '../lib/store.svelte'

  function iconFor(kind: 'info' | 'success' | 'error'): string {
    if (kind === 'success') return 'check_circle'
    if (kind === 'error') return 'error'
    return 'info'
  }
</script>

<div class="toasts" aria-live="polite" aria-atomic="false">
  {#each app.toasts as toast (toast.id)}
    <div
      class="toast"
      class:toast--success={toast.kind === 'success'}
      class:toast--error={toast.kind === 'error'}
      role="status"
      transition:fly={{ y: -14, duration: 200 }}
    >
      <Icon name={iconFor(toast.kind)} size={16} />
      <span class="toast-text">{toast.text}</span>
      <button class="toast-close" aria-label="Dismiss" onclick={() => app.dismissToast(toast.id)}>
        <Icon name="close" size={13} />
      </button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    top: 52px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 95;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    pointer-events: none;
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: min(560px, calc(100vw - 48px));
    padding: 10px 12px 10px 14px;
    border-radius: var(--radius-control);
    border: 1px solid color-mix(in oklab, var(--panel-dark-fg) 22%, transparent);
    border-left: 3.5px solid var(--accent);
    background: var(--panel-dark);
    color: var(--panel-dark-fg);
    box-shadow: 0 14px 34px -10px color-mix(in oklab, var(--panel-dark) 80%, transparent);
    font-size: 12.5px;
    font-weight: 500;
    pointer-events: auto;
  }
  .toast--success {
    border-left-color: var(--success);
  }
  .toast--error {
    border-left-color: var(--danger);
  }
  .toast :global(.msi) {
    color: var(--accent);
    flex: none;
  }
  /* 原先写死浅绿/浅橙，深色主题下与 toast 底色对比不足。
     改走语义 token，两套主题各自给值。 */
  .toast--success :global(.msi) {
    color: var(--success);
  }
  .toast--error :global(.msi) {
    color: var(--danger);
  }
  .toast-text {
    line-height: 1.5;
  }
  .toast-close {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: color-mix(in oklab, var(--panel-dark-fg) 60%, transparent);
    flex: none;
  }
  .toast-close:hover {
    background: color-mix(in oklab, var(--panel-dark-fg) 14%, transparent);
    color: var(--panel-dark-fg);
  }

  @media (max-width: 820px) {
    .toasts {
      top: 48px;
      left: 12px;
      right: 12px;
      transform: none;
    }
    .toast {
      max-width: 100%;
    }
  }
</style>
