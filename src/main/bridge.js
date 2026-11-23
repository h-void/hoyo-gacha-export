const electron = process.versions.electron ? require('electron') : {}
const { clipboard, ipcMain } = (typeof electron === 'object' && electron) ? electron : {}
const { getUrl, getApiUrl, deleteData } = require('./getData')
const { getIdMapVersions, refreshAllIdMaps } = require('./idMapStore')
const config = require('./config')

if (ipcMain) {
  ipcMain.handle('COPY_URL', async () => {
    const url = await getUrl(config.currentGame)
    if (url) {
      clipboard.writeText(url)
      return true
    }
    return false
  })

  ipcMain.handle('COPY_API_URL', async () => {
    const apiUrl = await getApiUrl(config.currentGame)
    if (apiUrl) {
      clipboard.writeText(apiUrl)
      return true
    }
    return false
  })

  ipcMain.handle('DELETE_DATA', async (event, uid, action, gameId) => {
    await deleteData(uid, action, gameId || config.currentGame)
  })

  ipcMain.handle('GET_ID_MAP_VERSIONS', async () => {
    return getIdMapVersions()
  })

  ipcMain.handle('REFRESH_ID_MAPS', async (event, force = false) => {
    await refreshAllIdMaps({ force: Boolean(force), respectTtl: !force })
    return getIdMapVersions()
  })
}
