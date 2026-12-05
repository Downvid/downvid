<script lang="ts">
  import { tick } from 'svelte'
  import { activityBands, activityLevel, buildActivity, type ActivityDay, type ActivityRange } from '../lib/activity'
  import { app } from '../lib/store.svelte'
  import { formatDate } from '../lib/format'
  import { getLocale, t } from '../lib/i18n.svelte'

  const periods = [30, 90, 365] as const
  let range = $state<ActivityRange>(365)
  const activity = $derived(buildActivity(app.history, new Date(), range))
  const days = $derived(activity.weeks.flat().filter((day): day is ActivityDay => day !== null))
  let selectedTime = $state<number | null>(null)
  let hovered = $state<ActivityDay | null>(null)
  let plot = $state<HTMLElement>()
  const selected = $derived(days.find((day) => day.date.getTime() === selectedTime) ?? activity.today)
  const active = $derived(hovered ?? selected)
  const monthFormat = $derived(new Intl.DateTimeFormat(getLocale(), { month: 'short' }))
  const numberFormat = $derived(new Intl.NumberFormat(getLocale()))

  function dayLabel(day: ActivityDay): string {
    return formatDate(day.date.getTime()) + ' · ' +
      (day.count ? t('activity.count', { count: day.count }) : t('activity.none'))
  }

  function selectPeriod(period: ActivityRange): void {
    range = period
    selectedTime = null
    hovered = null
  }

  $effect(() => {
    const period = range
    const scroller = plot
    // 窄窗口里完整年度若需要横移，先显示最近日期。
    if (scroller) void tick().then(() => {
      if (period === range) scroller.scrollLeft = scroller.scrollWidth
    })
  })

  function onDayKey(event: KeyboardEvent, day: ActivityDay): void {
    // 周按列排列，上下移动一天、左右移动一周。
    const delta: Record<string, number> = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -7, ArrowRight: 7 }
    const offset = delta[event.key]
    if (!offset) return
    event.preventDefault()
    const index = days.findIndex((item) => item.date.getTime() === day.date.getTime())
    const target = days[Math.max(0, Math.min(days.length - 1, index + offset))]
    if (!target) return
    selectedTime = target.date.getTime()
    hovered = null
    plot?.querySelector<HTMLButtonElement>(`[data-day="${selectedTime}"]`)?.focus()
  }
</script>

<section class="activity-panel sheet" aria-label={t('activity.title')}>
  <div class="heatmap-block">
    <div class="activity-head">
      <span class="readout num" aria-live="polite">{dayLabel(active)}</span>
      <div class="seg periods" role="group" aria-label={t('activity.range')}>
        {#each periods as period (period)}
          <button type="button" class:is-active={range === period} aria-pressed={range === period}
            onclick={() => selectPeriod(period)}>{t('activity.period', { days: period })}</button>
        {/each}
      </div>
    </div>

    <div class="plot scroll" bind:this={plot}>
      <div class="calendar" style="--activity-weeks:{activity.weeks.length}">
        <div class="months" aria-hidden="true">
          {#each activity.months as label (label.week)}
            <span class="month" style:grid-column={label.week + 1}>
              {monthFormat.format(new Date(2000, label.month, 1))}
            </span>
          {/each}
        </div>
        <div class="heatmap">
          {#each activity.weeks as week, index (index)}
            <div class="week">
              {#each week as day, row (row)}
                {#if day}
                  <button type="button" class="cell level-{activityLevel(day.count)}"
                    data-day={day.date.getTime()}
                    title={dayLabel(day)} aria-label={dayLabel(day)}
                    aria-pressed={day === selected} tabindex={day === selected ? 0 : -1}
                    onmouseenter={() => (hovered = day)}
                    onmouseleave={() => (hovered = null)}
                    onclick={() => (selectedTime = day.date.getTime())}
                    onkeydown={(event) => onDayKey(event, day)}
                  ></button>
                {:else}
                  <span class="cell is-void"></span>
                {/if}
              {/each}
            </div>
          {/each}
        </div>
      </div>
    </div>

    <div class="legend">
      <span>{t('activity.less')}</span>
      {#each activityBands as threshold, level (threshold)}
        {@const next = activityBands[level + 1]}
        {@const band = next === undefined ? `${threshold}+` : next === threshold + 1 ? `${threshold}` : `${threshold}–${next - 1}`}
        <span class="legend-item"><span class="legend-cell level-{level}"></span><span class="num">{band}</span></span>
      {/each}
      <span>{t('activity.more')}</span>
    </div>
  </div>

  <dl class="stats">
    <div class="stat">
      <dt>{t('activity.total')}</dt>
      <dd class="display num">{numberFormat.format(activity.total)}</dd>
    </div>
    <div class="stat">
      <dt>{t('activity.activeDays')}</dt>
      <dd class="display num">{numberFormat.format(activity.activeDays)}</dd>
    </div>
    <div class="stat">
      <dt>{t('activity.streak')}</dt>
      <dd class="display num">{numberFormat.format(activity.streak)}</dd>
    </div>
  </dl>
</section>

<style>
  .activity-panel {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(125px, 19%);
    padding: clamp(12px, 1.6vh, 18px);
    gap: clamp(12px, 2vw, 20px);
  }
  .heatmap-block { min-width: 0; }
  .activity-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 4px 12px;
    flex-wrap: wrap;
    margin-bottom: 8px;
  }
  .readout, .legend { font-size: 10px; color: var(--color-on-surface-variant); }
  .periods button { min-height: 26px; font-size: 10px; }
  .plot { container-type: inline-size; overflow-x: auto; padding: 0 2px 3px; }
  .calendar {
    width: max-content;
    margin-inline: auto;
  }
  .months, .heatmap {
    display: grid;
    grid-template-columns: repeat(
      var(--activity-weeks),
      calc(clamp(7px, (100cqw + 3px) / var(--activity-weeks), 19px) - 3px)
    );
    gap: 3px;
  }
  .months { height: 15px; }
  .month {
    font-family: var(--font-code);
    font-size: 9px;
    color: var(--color-on-surface-variant);
    white-space: nowrap;
  }
  .week { display: grid; gap: 3px; }
  .cell, .legend-cell {
    display: block;
    border-radius: 3px;
    background: var(--activity-empty);
  }
  .cell {
    box-sizing: border-box;
    padding: 0;
    border: 0;
    width: 100%;
    aspect-ratio: 1;
  }
  .cell.is-void { background: transparent; }
  .cell[aria-pressed='true'] { box-shadow: inset 0 0 0 1px var(--accent-deep); }
  .cell:not(.is-void):hover,
  .cell:focus-visible {
    outline: 2px solid var(--accent-deep);
    outline-offset: 0;
  }
  .level-1 { background: var(--activity-low); }
  .level-2 { background: var(--activity-light); }
  .level-3 { background: var(--activity-medium); }
  .level-4 { background: var(--activity-high); }
  .level-5 { background: var(--activity-peak); }
  .legend, .legend-item { display: flex; align-items: center; }
  .legend { gap: 7px; flex-wrap: wrap; margin-top: 6px; }
  .legend-item { gap: 3px; }
  .legend-cell { width: 9px; height: 9px; }
  .stats {
    margin: 0;
    display: grid;
    grid-template-rows: repeat(3, 1fr);
    border-left: 1px solid var(--rule);
    padding-left: 14px;
  }
  .stat {
    display: flex;
    flex-direction: column-reverse;
    justify-content: center;
    gap: 3px;
    padding: 4px 0;
  }
  .stat + .stat { border-top: 1px solid var(--rule-soft); }
  .stat dt { color: var(--color-on-surface-variant); font-size: 10px; }
  .stat dd { margin: 0; color: var(--ink-strong); font-size: 23px; font-weight: 700; line-height: 1; }
  @media (max-width: 820px) {
    .activity-panel { grid-template-columns: minmax(0, 1fr); }
    .stats {
      grid-template-columns: repeat(3, 1fr);
      grid-template-rows: auto;
      border-left: 0;
      border-top: 1px solid var(--rule);
      padding-left: 0;
      padding-top: 7px;
    }
    .stat + .stat { border-top: 0; padding-left: 8px; border-left: 1px solid var(--rule); }
  }
</style>
