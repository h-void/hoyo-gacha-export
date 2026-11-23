const fs = require('fs-extra')
const path = require('path')
const { ID_JSON } = require('../games/registry')
const { getGameDataPath, saveJSON, httpFetch } = require('./utils')

const ID_MAP_GAMES = Object.freeze(['starrail', 'zzz'])
const CACHE_FILE_NAME = 'idJson-cache.json'
const CACHE_TTL_MS = 24 * 60 * 60 * 1000
const MISS_COOLDOWN_MS = 5 * 60 * 1000
const MIN_ENTRY_COUNT = 50
const DEFAULT_FETCH_TIMEOUT_MS = 12 * 1000

const memoryCache = new Map()
const inFlightRefreshes = new Map()
const lastAttemptAt = new Map()

const isPlainObject = (value) => {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

const getRemoteIdMapUrls = (gameId) => {
  return [
    `https://raw.githubusercontent.com/h-void/hoyo-gacha-export/main/src/games/${gameId}/idJson.json`,
    `https://cdn.jsdelivr.net/gh/h-void/hoyo-gacha-export@main/src/games/${gameId}/idJson.json`
  ]
}

const parseVersionParts = (version) => {
  return String(version || '')
    .trim()
    .replace(/^v/i, '')
    .split(/[^0-9]+/)
    .filter(Boolean)
    .map(part => Number.parseInt(part, 10))
}

const compareVersionStrings = (a, b) => {
  const partsA = parseVersionParts(a)
  const partsB = parseVersionParts(b)
  const len = Math.max(partsA.length, partsB.length)
  for (let i = 0; i < len; i++) {
    const va = partsA[i] || 0
    const vb = partsB[i] || 0
    if (va !== vb) return va > vb ? 1 : -1
  }
  return 0
}

const countIdMapEntries = (payload) => {
  if (!isPlainObject(payload)) return 0
  let maxCount = 0
  for (const [key, value] of Object.entries(payload)) {
    if (key === 'version' || !isPlainObject(value)) continue
    const count = Object.keys(value).length
    if (count > maxCount) maxCount = count
  }
  return maxCount
}

const isValidIdMapPayload = (payload) => {
  if (!isPlainObject(payload)) return false
  if (typeof payload.version !== 'string' || !payload.version.trim()) return false
  if (!isPlainObject(payload['zh-cn']) || !isPlainObject(payload['en-us'])) return false
  return countIdMapEntries(payload) >= MIN_ENTRY_COUNT
}

const isCandidateBetter = (candidate, baseline) => {
  if (!isValidIdMapPayload(candidate)) return false
  if (!isValidIdMapPayload(baseline)) return true
  const cmp = compareVersionStrings(candidate.version, baseline.version)
  if (cmp > 0) return true
  if (cmp < 0) return false
  return countIdMapEntries(candidate) > countIdMapEntries(baseline)
}

const isCandidateAtLeastAsNew = (candidate, baseline) => {
  if (!isValidIdMapPayload(candidate)) return false
  if (!isValidIdMapPayload(baseline)) return true
  const cmp = compareVersionStrings(candidate.version, baseline.version)
  if (cmp > 0) return true
  if (cmp < 0) return false
  return countIdMapEntries(candidate) >= countIdMapEntries(baseline)
}

const getCacheFilePath = (gameId) => {
  return path.join(getGameDataPath(gameId), CACHE_FILE_NAME)
}

const readCachedEnvelopeSync = (gameId) => {
  try {
    const cachePath = getCacheFilePath(gameId)
    if (!fs.existsSync(cachePath)) return null
    const raw = fs.readJSONSync(cachePath)
    if (!isPlainObject(raw) || !isValidIdMapPayload(raw.data)) {
      return null
    }
    return {
      data: raw.data,
      fetchedAt: typeof raw.fetchedAt === 'number' ? raw.fetchedAt : 0,
      source: typeof raw.source === 'string' ? raw.source : 'remote'
    }
  } catch (e) {
    return null
  }
}

const getActiveIdMap = (gameId) => {
  const bundled = ID_JSON[gameId]
  if (!bundled) {
    return { data: {}, version: '', origin: 'bundled', fetchedAt: 0 }
  }

  if (memoryCache.has(gameId)) {
    return memoryCache.get(gameId)
  }

  const cached = readCachedEnvelopeSync(gameId)
  let active
  if (cached && isCandidateBetter(cached.data, bundled)) {
    active = {
      data: cached.data,
      version: cached.data.version,
      origin: 'hot-cache',
      fetchedAt: cached.fetchedAt
    }
  } else {
    active = {
      data: bundled,
      version: bundled.version || '',
      origin: 'bundled',
      fetchedAt: cached ? cached.fetchedAt : 0
    }
  }
  memoryCache.set(gameId, active)
  return active
}

const getIdMapVersions = () => {
  const out = {}
  for (const gameId of ID_MAP_GAMES) {
    const active = getActiveIdMap(gameId)
    out[gameId] = {
      version: active.version,
      origin: active.origin,
      fetchedAt: active.fetchedAt
    }
  }
  return out
}

const refreshIdMap = async (gameId, options = {}) => {
  if (!ID_JSON[gameId]) {
    return { updated: false, version: '', origin: 'bundled', data: {} }
  }

  const {
    force = false,
    respectTtl = false,
    respectCooldown = false,
    urls = getRemoteIdMapUrls(gameId),
    fetchFn = httpFetch,
    now = Date.now(),
    timeout = DEFAULT_FETCH_TIMEOUT_MS
  } = options

  const current = getActiveIdMap(gameId)

  if (!force) {
    if (respectTtl && current.fetchedAt > 0 && now - current.fetchedAt < CACHE_TTL_MS) {
      return { updated: false, version: current.version, origin: current.origin, data: current.data }
    }
    const lastAttempt = lastAttemptAt.get(gameId) || 0
    if (respectCooldown && lastAttempt > 0 && now - lastAttempt < MISS_COOLDOWN_MS) {
      return { updated: false, version: current.version, origin: current.origin, data: current.data }
    }
  }

  if (inFlightRefreshes.has(gameId)) {
    return await inFlightRefreshes.get(gameId)
  }

  const task = (async () => {
    lastAttemptAt.set(gameId, now)
    let fetchedPayload = null
    let usedSource = ''

    for (const url of urls) {
      try {
        const res = await fetchFn(url, {
          timeout,
          headers: { Accept: 'application/json' }
        })
        if (!res || !res.ok) continue
        const parsed = await res.json()
        if (isValidIdMapPayload(parsed)) {
          fetchedPayload = parsed
          usedSource = url
          break
        }
      } catch (e) {
        // Try next mirror silently
      }
    }

    if (!fetchedPayload || !isCandidateAtLeastAsNew(fetchedPayload, current.data)) {
      return { updated: false, version: current.version, origin: current.origin, data: current.data }
    }

    const improved = isCandidateBetter(fetchedPayload, current.data)
    const nextOrigin = isCandidateBetter(fetchedPayload, ID_JSON[gameId]) ? 'hot-cache' : 'bundled'
    const nextEntry = {
      data: nextOrigin === 'hot-cache' ? fetchedPayload : ID_JSON[gameId],
      version: nextOrigin === 'hot-cache' ? fetchedPayload.version : (ID_JSON[gameId].version || ''),
      origin: nextOrigin,
      fetchedAt: now
    }

    await saveJSON(CACHE_FILE_NAME, {
      fetchedAt: now,
      source: usedSource,
      data: fetchedPayload
    }, gameId)

    memoryCache.set(gameId, nextEntry)
    return {
      updated: improved,
      version: nextEntry.version,
      origin: nextEntry.origin,
      data: nextEntry.data
    }
  })()

  inFlightRefreshes.set(gameId, task)
  try {
    return await task
  } finally {
    inFlightRefreshes.delete(gameId)
  }
}

const refreshAllIdMaps = async (options = {}) => {
  const results = {}
  for (const gameId of ID_MAP_GAMES) {
    results[gameId] = await refreshIdMap(gameId, options)
  }
  return results
}

const hasUnresolvedItemIds = (idMap, targetLang, records, sourceLang = '') => {
  if (!Array.isArray(records) || records.length === 0) return false
  const langDict = idMap?.[targetLang] || idMap?.['zh-cn'] || idMap?.['en-us'] || {}
  const crossLanguage = Boolean(sourceLang && targetLang && sourceLang !== targetLang)
  for (const entry of records) {
    if (!entry || typeof entry !== 'object') continue
    const itemId = entry.item_id != null ? String(entry.item_id).trim() : ''
    if (!itemId || langDict[itemId]) continue
    const missingFields = !entry.name || !entry.item_type || !entry.rank_type
    if (missingFields || crossLanguage) {
      return true
    }
  }
  return false
}

const ensureIdMapForRecords = async (gameId, targetLang, records, options = {}) => {
  const active = getActiveIdMap(gameId)
  if (!ID_JSON[gameId]) return active.data
  if (!hasUnresolvedItemIds(active.data, targetLang, records, options.sourceLang)) {
    return active.data
  }
  const refreshed = await refreshIdMap(gameId, {
    respectCooldown: true,
    ...options
  })
  return refreshed.data
}

const resetIdMapMemoryCache = () => {
  memoryCache.clear()
  inFlightRefreshes.clear()
  lastAttemptAt.clear()
}

module.exports = {
  ID_MAP_GAMES,
  CACHE_FILE_NAME,
  CACHE_TTL_MS,
  MISS_COOLDOWN_MS,
  getRemoteIdMapUrls,
  compareVersionStrings,
  countIdMapEntries,
  isValidIdMapPayload,
  isCandidateBetter,
  getActiveIdMap,
  getIdMapVersions,
  refreshIdMap,
  refreshAllIdMaps,
  ensureIdMapForRecords,
  resetIdMapMemoryCache
}
