import { invoke as tauriInvoke } from '@tauri-apps/api/core'
import { listen as tauriListen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { openUrl } from '@tauri-apps/plugin-opener'

function toMap(entriesOrMap) {
  if (entriesOrMap instanceof Map) return entriesOrMap
  if (Array.isArray(entriesOrMap)) return new Map(entriesOrMap)
  if (entriesOrMap && typeof entriesOrMap === 'object') {
    return new Map(Object.entries(entriesOrMap))
  }
  return new Map()
}

export function hydrateAccount(account) {
  if (!account || typeof account !== 'object') return account
  return {
    ...account,
    typeMap: toMap(account.typeMap),
    result: toMap(account.result)
  }
}

export function hydrateDataPayload(payload) {
  if (!payload || typeof payload !== 'object') return payload
  const rawEntries = Array.isArray(payload.dataMap)
    ? payload.dataMap
    : payload.dataMap instanceof Map
      ? Array.from(payload.dataMap.entries())
      : Object.entries(payload.dataMap || {})
  const hydratedMap = new Map()
  for (const [uid, acc] of rawEntries) {
    hydratedMap.set(uid, hydrateAccount(acc))
  }
  return {
    ...payload,
    dataMap: hydratedMap
  }
}

export async function invokeBridge(channel, ...args) {
  switch (channel) {
    case 'RELAUNCH':
      return await tauriInvoke('relaunch_app')
    case 'COPY_URL':
      return await tauriInvoke('copy_url')
    case 'COPY_API_URL':
      return await tauriInvoke('copy_api_url')
    case 'DELETE_DATA':
      return await tauriInvoke('delete_data', {
        uid: String(args[0] ?? ''),
        action: Boolean(args[1]),
        gameId: args[2] ?? null
      })
    case 'GET_ID_MAP_VERSIONS':
      return await tauriInvoke('get_id_map_versions')
    case 'REFRESH_ID_MAPS':
      return await tauriInvoke('refresh_id_maps', { force: Boolean(args[0]) })
    case 'FETCH_DATA': {
      const res = await tauriInvoke('fetch_data', {
        param: args[0] != null ? String(args[0]) : null
      })
      return res ? hydrateDataPayload(res) : false
    }
    case 'READ_DATA': {
      const res = await tauriInvoke('read_data')
      return hydrateDataPayload(res)
    }
    case 'FORCE_READ_DATA': {
      const res = await tauriInvoke('force_read_data')
      return hydrateDataPayload(res)
    }
    case 'SWITCH_GAME': {
      const res = await tauriInvoke('switch_game', { gameId: String(args[0] ?? 'genshin') })
      return hydrateDataPayload(res)
    }
    case 'CHANGE_UID':
      return await tauriInvoke('change_uid', {
        uid: args[0] ?? 0,
        gameId: args[1] ?? null
      })
    case 'GET_CONFIG':
      return await tauriInvoke('get_config')
    case 'LANG_MAP': {
      const entries = await tauriInvoke('lang_map')
      return toMap(entries)
    }
    case 'SAVE_CONFIG': {
      const tuple = Array.isArray(args[0]) ? args[0] : [args[0], args[1]]
      return await tauriInvoke('save_config', {
        key: String(tuple[0]),
        value: tuple[1]
      })
    }
    case 'DISABLE_PROXY':
      return await tauriInvoke('disable_proxy')
    case 'I18N_DATA':
      return await tauriInvoke('i18n_data')
    case 'OPEN_CACHE_FOLDER':
      return await tauriInvoke('open_cache_folder')
    case 'SAVE_EXCEL':
      return await tauriInvoke('save_excel')
    case 'EXPORT_UIGF_JSON':
      return await tauriInvoke('export_uigf_json', {
        selections: Array.isArray(args[0]) ? args[0] : null,
        uigfVersion: args[1] != null ? String(args[1]) : '4.2'
      })
    case 'EXPORT_GAME_JSON':
      return await tauriInvoke('export_game_json', {
        gameId: args[0] != null ? String(args[0]) : null,
        targetUid: args[1] != null && args[1] !== 0 ? String(args[1]) : null
      })
    case 'IMPORT_UIGF_JSON': {
      const res = await tauriInvoke('import_uigf_json')
      if (res === 'canceled') return 'canceled'
      return res ? hydrateDataPayload(res) : null
    }
    default:
      throw new Error(`Unknown IPC channel: ${channel}`)
  }
}

export function onBridgeEvent(channel, handler) {
  return tauriListen(channel, (event) => {
    handler(event, event.payload)
  })
}

export async function openExternalUrl(url) {
  if (!url) return
  await openUrl(String(url))
}

export async function setNativeWindowTitle(title) {
  try {
    await getCurrentWindow().setTitle(String(title))
  } catch {
    // Ignore outside Tauri runtime (e.g. browser preview)
  }
}

export const ipcRenderer = {
  invoke: invokeBridge,
  on: onBridgeEvent
}

export const shell = {
  openExternal: openExternalUrl
}
