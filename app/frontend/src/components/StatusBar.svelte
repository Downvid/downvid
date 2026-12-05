<script lang="ts">
  import Icon from './Icon.svelte'
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'

  function openDeps(): void {
    app.setTab('settings')
    app.settingsSection = 'deps'
  }
  const ytdlpDep = $derived(app.deps.find((d) => d.id === 'yt-dlp'))
  const depLabel = $derived.by(() => {
    if (!ytdlpDep) return 'yt-dlp'
    if (ytdlpDep.version) {
      return ytdlpDep.stale
        ? `yt-dlp ${ytdlpDep.version} (${t('settings.depsOutdated')})`
        : `yt-dlp ${ytdlpDep.version}`
    }
    return ytdlpDep.stale
      ? `yt-dlp (${t('settings.depsOutdated')})`
      : `yt-dlp (${t('settings.depsMissing')})`
  })
</script>

<footer class="statusbar">
  <button class="status-btn" onclick={openDeps} title={t('settings.navDeps')}>
    <span class="dot" class:dot--danger={!app.depsReady}></span>
    <span>{app.depsReady ? t('status.deps') : t('status.depsMissing')}</span>
    <span class="status-sep">·</span>
    <span class="num">{depLabel}</span>
  </button>

  <span class="grow"></span>

  <button class="status-btn" onclick={() => app.openDownloadDir()} title={t('status.openFolder')}>
    <Icon name="folder" size={13} />
    <span>{t('status.storage', { size: app.freeStorageLabel })}</span>
  </button>
</footer>

<style>
  .status-sep {
    opacity: 0.45;
  }
</style>
