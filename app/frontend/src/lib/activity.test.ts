import { describe, expect, it } from 'vitest'
import { activityLevel, buildActivity } from './activity'

const now = new Date(2026, 0, 8, 12)
function downloads(daysAgo: number, count = 1) {
  const date = new Date(now)
  date.setDate(date.getDate() - daysAgo)
  return Array.from({ length: count }, () => ({ createdAt: date.getTime() }))
}

describe('下载活动', () => {
  it('按本地日期聚合，且切换范围时总数和活跃天数一起变化', () => {
    const history = [
      ...downloads(0, 2), ...downloads(29), ...downloads(30, 3), ...downloads(89, 4),
      ...downloads(90, 5), ...downloads(364, 6), ...downloads(365, 7),
      ...downloads(-1, 8), { createdAt: Number.NaN },
    ]
    const month = buildActivity(history, now, 30)
    const quarter = buildActivity(history, now, 90)
    const year = buildActivity(history, now, 365)
    expect([month.total, month.activeDays, month.today.count]).toEqual([3, 2, 2])
    expect([quarter.total, quarter.activeDays]).toEqual([10, 4])
    expect([year.total, year.activeDays]).toEqual([21, 6])
    expect(year.weeks.flat().filter(Boolean)).toHaveLength(365)
    expect(month.weeks.every((week) => week.length === 7)).toBe(true)
    expect(month.months).toEqual([{ month: 11, week: 0 }, { month: 0, week: 4 }])
  })

  it('今天未下载时还能延续昨天的纪录，断了一天就清零', () => {
    expect(buildActivity([...downloads(1), ...downloads(2, 3)], now, 30).streak).toBe(2)
    expect(buildActivity([...downloads(0), ...downloads(1), ...downloads(2)], now).streak).toBe(3)
    expect(buildActivity(downloads(2), now).streak).toBe(0)
    expect(buildActivity([], now).activeDays).toBe(0)
    const long = Array.from({ length: 40 }, (_, day) => downloads(day)).flat()
    expect(buildActivity(long, now, 30).streak).toBe(40)
  })

  it('颜色分档在边界处不跳档', () => {
    expect([-1, 0, 1, 2, 3, 4, 5, 7, 8, 28].map(activityLevel)).toEqual([0, 0, 1, 2, 3, 3, 4, 4, 5, 5])
  })
})
