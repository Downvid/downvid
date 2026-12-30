<script lang="ts">
  import { tick } from 'svelte'
  import Icon from './Icon.svelte'
  import GitHubIcon from './GitHubIcon.svelte'
  import TelegramIcon from './TelegramIcon.svelte'
  import logo from '../assets/logo.png'
  import donate from '../assets/donate.jpg'
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import { APP_VERSION, BUILD_DATE, REPO_URL, WEBSITE_URL } from '../lib/constants'
  import { openExternal } from '../lib/backend'
  import { AFDIAN_URL, CONTACT_EMAIL, TELEGRAM_URL, contactMailto } from '../../../../shared/app'

  const ISSUES_URL = REPO_URL + '/issues/new'
  const LICENSE_URL = REPO_URL + '/blob/main/LICENSE'
  const year = new Date().getFullYear()

  const sponsorMailto = $derived(contactMailto({ subject: t('about.mailSubjectSponsor') }))
  const businessMailto = $derived(contactMailto({ subject: t('about.mailSubjectBusiness') }))
  const checking = $derived(app.updateInfo.status === 'checking')
  const available = $derived(app.updateInfo.status === 'available')
  const updateLabel = $derived(
    checking
      ? t('settings.checking')
      : available
        ? t('about.updateAvailable', { version: app.updateInfo.version ?? '' })
        : t('about.update'),
  )

  /** 固定贡献者名单，不走 GitHub API（未认证限额 60 次/小时，很容易 403）。 */
  const CONTRIBUTORS = [
    { login: 'yxxbc', role: 'DEV' },
    { login: 'cshuangyy', role: '' },
    { login: 'hailaij', role: 'CONTRIBUTOR' },
    { login: 'jwfstars', role: 'CONTRIBUTOR' },
    { login: 'zerow', role: 'CONTRIBUTOR' },
    { login: 'linuztx', role: 'CONTRIBUTOR' },
    { login: 'Glaroday', role: 'CONTRIBUTOR' },
    { login: 'Burakceliks', role: 'CONTRIBUTOR' },
    { login: 'JaviCKP', role: 'CONTRIBUTOR' },
  ] as const

  const links = $derived([
    {
      id: 'feedback',
      icon: 'bug_report',
      title: t('about.feedback'),
      url: ISSUES_URL,
    },
    {
      id: 'telegram',
      icon: 'forum',
      title: t('about.telegram'),
      url: TELEGRAM_URL,
    },
    {
      id: 'website',
      icon: 'public',
      title: t('about.website'),
      url: WEBSITE_URL,
    },
    {
      id: 'repo',
      icon: 'code',
      title: t('about.repo'),
      url: REPO_URL,
    },
    {
      id: 'license',
      icon: 'gavel',
      title: t('about.license'),
      url: LICENSE_URL,
    },
  ])

  let supportDialog: HTMLDialogElement
  let supportOpen = $state(false)

  async function openSupport(): Promise<void> {
    if (supportOpen) return
    supportOpen = true
    await tick()
    if (!supportDialog?.isConnected) return
    supportDialog.showModal()
    void app.loadSponsors()
  }

  function onUpdateClick(): void {
    if (available) app.openUpdateDialog()
    else void app.checkUpdate()
  }
</script>

<div class="about-view">
  <header class="sheet identity">
    <img class="identity-logo" src={logo} alt="" />
    <div class="identity-copy">
      <div class="identity-heading">
        <h1>DownVid</h1>
        <span class="identity-version num">v{app.version || APP_VERSION}</span>
      </div>
      <p>{t('about.intro')}</p>
      <span class="identity-build num">{t('about.build')} {app.buildDate || BUILD_DATE}</span>
    </div>
    <button
      type="button"
      class="btn btn-sm update-btn"
      class:btn-primary={available}
      class:btn-ghost={!available}
      disabled={checking}
      onclick={onUpdateClick}
    >
      {#if checking}
        <Icon name="refresh" size={15} class="spin" />
      {:else if available}
        <Icon name="system_update" size={15} />
      {:else}
        <Icon name="update" size={15} />
      {/if}
      <span aria-live="polite">{updateLabel}</span>
    </button>
  </header>

  <div class="about-directory">
    <section class="about-section about-contributors" aria-labelledby="about-contributors">
      <h2 id="about-contributors">{t('about.contributors')}</h2>
      <div class="contributors-grid">
        {#each CONTRIBUTORS as person (person.login)}
          <button
            type="button"
            class="contributor-chip"
            class:recent-contributor={person.login === 'Burakceliks'}
            onclick={() => openExternal('https://github.com/' + person.login)}
            title={'GitHub: ' + person.login}
          >
            <span class="chip-avatar">
              <span aria-hidden="true">{person.login.slice(0, 1).toUpperCase()}</span>
              <img
                src={'https://github.com/' + person.login + '.png?size=72'}
                alt=""
                loading="lazy"
                onerror={(event) => event.currentTarget.setAttribute('hidden', '')}
              />
            </span>
            <span class="chip-copy">
              <span class="chip-name num">{person.login}</span>
              {#if person.login === 'Burakceliks'}
                <span class="chip-note">{t('about.turkishReadme')}</span>
              {/if}
            </span>
            {#if person.role === 'DEV'}
              <span class="chip-role">{t('about.maintainer')}</span>
            {/if}
          </button>
        {/each}
      </div>
    </section>

    <section class="about-section about-links" aria-labelledby="about-links">
      <h2 id="about-links">{t('about.links')}</h2>
      <div class="links-grid">
        {#each links as link (link.id)}
          <button type="button" class="link-card" onclick={() => openExternal(link.url)}>
            <span class="link-icon">
              {#if link.id === 'repo'}
                <GitHubIcon size={16} />
              {:else if link.id === 'telegram'}
                <TelegramIcon size={16} />
              {:else if link.id === 'website'}
                <img src={logo} alt="" width="16" height="16" />
              {:else}
                <Icon name={link.icon} size={16} />
              {/if}
            </span>
            <span>{link.title}</span>
            <span class="link-arrow"><Icon name="north_east" size={12} /></span>
          </button>
        {/each}
      </div>
    </section>
  </div>

  <footer class="page-foot">
    <span class="num">© {year} DownVid · {t('about.licenseValue')}</span>
    <button type="button" class="btn btn-ghost btn-sm" onclick={openSupport}>
      <Icon name="favorite" size={15} />
      {t('about.support')}
    </button>
  </footer>
</div>

<dialog class="sheet support" bind:this={supportDialog} onclose={() => (supportOpen = false)} aria-labelledby="about-support">
  {#if supportOpen}
    <header class="support-head">
      <div>
        <h2 id="about-support">{t('about.support')}</h2>
        <p>{t('about.supportHint')}</p>
      </div>
      <button type="button" class="icon-btn" aria-label={t('common.close')} onclick={() => supportDialog.close()}>
        <Icon name="close" size={18} />
      </button>
    </header>
    <div class="support-grid">
      <!-- 微信赞赏：码直接放进卡片，与 README 的赞助章节一致 -->
      <div class="support-card support-qr">
        <img src={donate} alt={t('about.donateAlt')} />
        <span class="support-card-title">{t('about.cardWechat')}</span>
        <span class="support-card-note">{t('about.donateCaption')}</span>
      </div>

      <div class="support-side">
        <a
          class="support-card"
          href={AFDIAN_URL}
          target="_blank"
          rel="noopener noreferrer"
          onclick={(e) => {
            e.preventDefault()
            openExternal(AFDIAN_URL)
          }}
        >
          <span class="support-card-icon"><Icon name="favorite" size={15} /></span>
          <span class="support-card-body">
            <span class="support-card-title">{t('about.cardAfdian')}</span>
            <span class="support-card-note">{t('about.cardAfdianNote')}</span>
          </span>
        </a>
        <a
          class="support-card"
          href={sponsorMailto}
          onclick={(e) => {
            e.preventDefault()
            openExternal(sponsorMailto)
          }}
        >
          <span class="support-card-icon"><Icon name="mail" size={15} /></span>
          <span class="support-card-body">
            <span class="support-card-title">{t('about.cardOtherSponsor')}</span>
            <span class="support-card-email num">{CONTACT_EMAIL}</span>
          </span>
        </a>
        <a
          class="support-card"
          href={businessMailto}
          onclick={(e) => {
            e.preventDefault()
            openExternal(businessMailto)
          }}
        >
          <span class="support-card-icon"><Icon name="campaign" size={15} /></span>
          <span class="support-card-body">
            <span class="support-card-title">{t('about.contactBusiness')}</span>
            <span class="support-card-email num">{CONTACT_EMAIL}</span>
          </span>
        </a>
      </div>
    </div>

    <p class="support-note">{t('about.supportNoAds')}</p>

    {#if app.sponsors.length > 0}
      <section class="sponsors-section">
        <div class="section-head">
          <span class="section-label">{t('about.sponsors')}</span>
          <span class="section-rule"></span>
        </div>
        <div class="sponsors-grid">
          {#each app.sponsors as sponsor (sponsor.url)}
            <a
              class="sponsor-card"
              href={sponsor.url}
              target="_blank"
              rel="noopener noreferrer"
              onclick={(event) => {
                event.preventDefault()
                openExternal(sponsor.url)
              }}
            >
              <span class="sponsor-logo">
                {#if sponsor.logo}
                  <img src={sponsor.logo} alt="" />
                {:else}
                  <span class="sponsor-monogram">{sponsor.name.slice(0, 1).toUpperCase()}</span>
                {/if}
              </span>
              <span class="sponsor-body">
                <span class="sponsor-name">{sponsor.name}</span>
                {#if sponsor.note}
                  <span class="sponsor-note">{sponsor.note}</span>
                {/if}
              </span>
              <span class="sponsor-arrow"><Icon name="north_east" size={13} /></span>
            </a>
          {/each}
        </div>
      </section>
    {/if}

  {/if}
</dialog>

<style>
  .about-view {
    display: grid;
    gap: clamp(12px, 2.2vh, 22px);
    /* 必须显式 width:100%：父级是 grid（.view--about），
       而 container-type: inline-size 的行内尺寸包含会让自动宽度算成 0。 */
    width: 100%;
    max-width: 1000px;
    container-type: inline-size;
    margin: 0 auto;
  }
  .identity {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 14px;
    padding: clamp(12px, 2.5vh, 22px) clamp(12px, 2.5vw, 22px);
  }
  .identity-logo {
    width: 48px;
    height: 48px;
    border-radius: var(--radius-media);
    box-shadow: 0 0 0 1px var(--rule);
  }
  .identity-heading {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 8px;
  }
  .identity-heading h1 {
    margin: 0;
    font-family: var(--font-display);
    font-size: clamp(20px, 3vw, 27px);
    font-weight: 700;
    line-height: 1.1;
    color: var(--ink-strong);
  }
  .identity-version {
    align-self: center;
    padding: 1px 6px;
    border-radius: var(--radius-small);
    background: var(--accent-wash);
    color: var(--accent-deep);
    font-size: 11px;
  }
  .identity-copy p,
  .support-head p {
    margin: 4px 0 0;
    color: var(--color-on-surface-variant);
    font-size: 12px;
    line-height: 1.45;
  }
  .identity-build {
    color: var(--color-on-surface-variant);
    font-size: 10px;
  }
  .update-btn { justify-self: end; }

  .about-directory {
    display: grid;
    gap: clamp(12px, 2.2vh, 22px);
  }
  @container (min-width: 680px) {
    .about-directory {
      grid-template-columns: minmax(0, 1.85fr) minmax(0, 1fr);
      align-items: start;
    }
    .about-directory .links-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }

  .about-section h2,
  .support h2 {
    margin: 0 0 7px;
    font-size: 13px;
    font-weight: 650;
    color: var(--ink-strong);
  }
  .links-grid,
  .contributors-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(125px, 100%), 1fr));
    gap: 7px;
  }
  .links-grid {
    grid-template-columns: repeat(auto-fit, minmax(min(108px, 100%), 1fr));
  }
  .link-card,
  .contributor-chip {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 36px;
    min-width: 0;
    padding: 4px 9px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-control);
    background: var(--paper-raised);
    color: var(--ink);
    font-size: 12px;
    text-align: left;
  }
  .link-card:hover,
  .contributor-chip:hover {
    border-color: var(--accent-deep);
    background: var(--accent-wash);
  }
  .link-card:focus-visible,
  .contributor-chip:focus-visible {
    outline: 2px solid var(--accent-deep);
    outline-offset: 1px;
  }
  .link-icon,
  .link-arrow {
    display: flex;
    flex: none;
    color: var(--accent-deep);
  }
  .link-arrow {
    margin-left: auto;
    color: var(--color-on-surface-variant);
  }
  .chip-avatar {
    position: relative;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    box-shadow: 0 0 0 1px var(--rule-soft);
    overflow: hidden;
    flex: none;
    border-radius: 50%;
    background: var(--accent-wash);
    color: var(--accent-deep);
    font-weight: 600;
  }
  .chip-avatar img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .chip-copy { display: grid; min-width: 0; gap: 2px; }
  .chip-name { overflow-wrap: anywhere; }
  .chip-note {
    font-size: 9.5px;
    line-height: 1.2;
    color: var(--color-on-surface-variant);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .recent-contributor {
    border-color: color-mix(in oklab, var(--accent-deep) 28%, var(--rule));
  }
  .chip-role {
    margin-left: auto;
    color: var(--color-on-surface-variant);
    font-size: 9px;
    line-height: 1.15;
  }
  .page-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 6px 12px;
    padding-top: 7px;
    border-top: 1px solid var(--rule);
    color: var(--color-on-surface-variant);
    font-size: 10px;
  }

  .support {
    position: fixed;
    inset: 0;
    margin: auto;
    width: min(570px, calc(100% - 28px));
    max-height: calc(100dvh - 36px);
    overflow: auto;
    padding: 18px;
    background: var(--paper);
    color: var(--ink);
  }
  .support::backdrop {
    background: color-mix(in oklab, var(--ink-strong) 45%, transparent);
  }
  .support-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .support .section-head { margin: 14px 0 6px; }
  .support .section-label { font-size: 12px; font-weight: 600; }
  .support .section-rule { display: none; }

  .sponsors-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 10px;
  }
  .sponsor-card {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 10px 12px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-control);
    background: var(--paper-raised);
    text-decoration: none;
    transition:
      border-color var(--dur-base) var(--ease-out),
      background-color var(--dur-base) var(--ease-out);
  }
  .sponsor-card:hover {
    border-color: color-mix(in oklab, var(--accent-deep) 42%, transparent);
    background: color-mix(in oklab, var(--accent-wash) 40%, var(--paper-raised));
  }
  .sponsor-logo {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    flex: none;
    overflow: hidden;
    border: 1px solid var(--rule);
    border-radius: var(--radius-small);
    background: var(--paper);
    color: var(--accent-deep);
  }
  .sponsor-logo img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .sponsor-monogram {
    font-family: var(--font-display);
    font-size: 14px;
    font-weight: 600;
  }
  .sponsor-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .sponsor-name {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--ink);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .sponsor-note {
    font-size: 9.5px;
    line-height: 1.5;
    color: var(--color-on-surface-variant);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .sponsor-arrow {
    display: grid;
    place-items: center;
    margin-left: auto;
    color: var(--color-on-surface-variant);
    opacity: 0.55;
    transition:
      opacity var(--dur-base) var(--ease-out),
      color var(--dur-base) var(--ease-out);
  }
  .sponsor-card:hover .sponsor-arrow {
    opacity: 1;
    color: var(--accent-deep);
  }

  /* ---------- 赞助卡片（对齐 README 的赞助章节） ---------- */
  .support-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.05fr);
    gap: 10px;
    margin-top: 14px;
  }
  .support-side {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .support-card {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 10px 12px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-card);
    background: var(--paper-raised);
    text-decoration: none;
    transition:
      border-color var(--dur-base) var(--ease-out),
      background-color var(--dur-base) var(--ease-out);
  }
  a.support-card:hover {
    border-color: color-mix(in oklab, var(--accent-deep) 40%, transparent);
    background: color-mix(in oklab, var(--accent-wash) 35%, var(--paper-raised));
  }
  .support-qr {
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 14px 12px;
    text-align: center;
    justify-content: center;
  }
  .support-qr img {
    width: 176px;
    max-width: 100%;
    border-radius: 8px;
    border: 1px solid var(--rule);
    /* 故意用纯白：二维码需要足够对比度，不能跟随深色主题 */
    background: var(--on-solid);
  }
  .support-card-icon {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    flex: none;
    border-radius: var(--radius-control);
    background: var(--accent-wash);
    color: var(--accent-deep);
  }
  .support-card-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .support-card-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-strong);
  }
  .support-card-note,
  .support-card-email {
    font-size: 10px;
    line-height: 1.5;
    color: var(--color-on-surface-variant);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .support-note {
    margin: 12px 0 0;
    padding-top: 10px;
    border-top: 1px solid var(--rule-soft);
    font-size: 10.5px;
    line-height: 1.6;
    color: var(--color-on-surface-variant);
  }


  @media (max-width: 520px) {
    .identity {
      grid-template-columns: auto minmax(0, 1fr);
    }
    .update-btn {
      grid-column: 2;
      justify-self: start;
    }
    .support-grid { grid-template-columns: minmax(0, 1fr); }
  }
</style>
