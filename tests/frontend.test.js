import { describe, it, expect } from 'vitest'
import gachaDetail from '../src/renderer/gachaDetail.js'
import { formatMaskedUid } from '../src/renderer/utils.js'
import { hydrateAccount, hydrateDataPayload } from '../src/renderer/bridge.js'

describe('hoyo-gacha-export frontend', () => {
  it('computes Genshin 5-star/4-star stats including 400 wishType', () => {
    const result = new Map([
      [
        '301',
        [
          ['2026-01-01 00:00:01', 'Debate Club', '武器', 3, '301', '1'],
          ['2026-01-01 00:00:02', 'Fischl', '角色', 4, '301', '2'],
          ['2026-01-01 00:00:03', 'Furina', '角色', 5, '400', '3']
        ]
      ]
    ])
    const detail = gachaDetail(result, 'genshin')
    const pool = detail.get('301')
    expect(pool.total).toBe(3)
    expect(pool.count5).toBe(1)
    expect(pool.count4).toBe(1)
    expect(pool.count3).toBe(1)
    expect(pool.ssrPos[0][0]).toBe('Furina')
    expect(pool.ssrPos[0][3]).toBe('400')
  })

  it('computes Beyond Event 5-star vs Standard 4-star pity and typeMap2..5', () => {
    const result = new Map([
      [
        '2000',
        [
          { id: '1', item_name: 'Set A', item_type: '装扮套装', rank_type: '5', op_gacha_type: '20011', time: '2026-01-01 00:00:01' },
          { id: '2', item_name: 'Part B', item_type: '装扮部件', rank_type: '3', op_gacha_type: '20011', time: '2026-01-01 00:00:02' }
        ]
      ],
      [
        '1000',
        [
          { id: '3', item_name: 'Low', item_type: '装扮部件', rank_type: '2', time: '2026-01-01 00:00:03' },
          { id: '4', item_name: 'Mid', item_type: '装扮部件', rank_type: '4', time: '2026-01-01 00:00:04' }
        ]
      ]
    ])
    const detail = gachaDetail(result, 'beyond')
    expect(detail.get('2000').count5).toBe(1)
    expect(detail.get('2000').countMio).toBe(1)
    expect(detail.get('1000').count4).toBe(1)
    expect(detail.get('1000').count2).toBe(1)
    expect(detail.get('1000').countMio).toBe(0)
  })

  it('computes ZZZ localized labels (W-Engines, Agents, Bangboo)', () => {
    const result = new Map([
      [
        '2',
        [
          { id: '1', name: 'Ellen', item_type: 'Agents', rank_type: '4', time: '2026-01-01 00:00:01' },
          { id: '2', name: 'Steel Cushion', item_type: 'W-Engines', rank_type: '3', time: '2026-01-01 00:00:02' }
        ]
      ],
      [
        '5',
        [
          { id: '3', name: 'Butler', item_type: 'ボンプ', rank_type: '4', time: '2026-01-01 00:00:03' },
          { id: '4', name: 'Sharkboo', item_type: '「Bangboo」', rank_type: '3', time: '2026-01-01 00:00:04' }
        ]
      ]
    ])
    const detail = gachaDetail(result, 'zzz')
    expect(detail.get('2').count4c).toBe(1)
    expect(detail.get('2').count3w).toBe(1)
    expect(detail.get('5').count4b).toBe(1)
    expect(detail.get('5').count3b).toBe(1)
  })

  it('masks UIDs cleanly and hydrates Tauri payload entry arrays into JS Maps', () => {
    expect(formatMaskedUid('100012345', true)).toBe('100***345')
    expect(formatMaskedUid('100012345', false)).toBe('100012345')

    const acc = hydrateAccount({
      uid: '10001',
      typeMap: [['301', 'Wish']],
      result: [['301', []]]
    })
    expect(acc.typeMap instanceof Map).toBe(true)
    expect(acc.result instanceof Map).toBe(true)
    expect(acc.typeMap.get('301')).toBe('Wish')

    const payload = hydrateDataPayload({
      game: 'genshin',
      current: '10001',
      dataMap: [['10001', { uid: '10001', typeMap: [['301', 'Wish']], result: [['301', []]] }]]
    })
    expect(payload.dataMap instanceof Map).toBe(true)
    expect(payload.dataMap.get('10001').typeMap.get('301')).toBe('Wish')
  })
})
