const ExcelJS = require('./module/exceljs.min.js')
const { getData, getGachaType } = require('./getData')
const electron = process.versions.electron ? require('electron') : {}
const { app, ipcMain, dialog } = (typeof electron === 'object' && electron) ? electron : {}
const fs = require('fs-extra')
const path = require('path')
const config = require('./config')
const i18n = require('./i18n')
const { getGameAdapter } = require('../games/registry')
const { cloneDeep } = require('./utils')

function pad(num) {
  return `${num}`.padStart(2, '0')
}

function getTimeString() {
  const d = new Date()
  const YYYY = d.getFullYear()
  const MM = pad(d.getMonth() + 1)
  const DD = pad(d.getDate())
  const HH = pad(d.getHours())
  const mm = pad(d.getMinutes())
  const ss = pad(d.getSeconds())
  return `${YYYY}${MM}${DD}_${HH}${mm}${ss}`
}

const addRawSheet = (workbook, data) => {
  const sheet = workbook.addWorksheet('rawData', { views: [{ state: 'frozen', ySplit: 1 }] })
  const excelKeys = ['gacha_id', 'gacha_type', 'id', 'item_id', 'item_type', 'lang', 'name', 'rank_type', 'time', 'uid']
  sheet.columns = excelKeys.map((key) => ({
    header: key,
    key
  }))
  const rows = []
  for (const [poolKey, value] of data.result) {
    for (const log of value) {
      if (Array.isArray(log)) {
        rows.push([
          '',
          log[4] || poolKey,
          log[5] || '',
          '',
          log[2],
          data.lang,
          log[1],
          String(log[3]),
          log[0],
          data.uid
        ])
      } else {
        rows.push([
          log.gacha_id || log.schedule_id || log.pool_id || '',
          log.op_gacha_type || log.gacha_type || poolKey,
          log.id || '',
          log.item_id || '',
          log.item_type || '',
          data.lang,
          log.item_name || log.name || '',
          String(log.rank_type),
          log.time,
          data.uid
        ])
      }
    }
  }
  sheet.addRows(rows)
}

const styleCellBorderAndFill = (cell, fillArgb = 'ffebebeb') => {
  cell.border = {
    top: { style: 'thin', color: { argb: 'ffc4c2bf' } },
    left: { style: 'thin', color: { argb: 'ffc4c2bf' } },
    bottom: { style: 'thin', color: { argb: 'ffc4c2bf' } },
    right: { style: 'thin', color: { argb: 'ffc4c2bf' } }
  }
  cell.fill = {
    type: 'pattern',
    pattern: 'solid',
    fgColor: { argb: fillArgb }
  }
}

const getSheetName = (rawName, key, usedSheetNames = null) => {
  const label = String(rawName || '').replace(/[*?:\/\\\[\]]/g, ' ').trim() || `Pool_${key}`
  let sheetName = label
  if (sheetName.length > 31) {
    // ExcelJS truncates sheet names at 31 chars, which can drop the distinguishing
    // suffix of long localized pool names (e.g. Portuguese Star Rail warp types).
    const prefix = `${key} …`
    const maxTail = 31 - prefix.length
    sheetName = maxTail > 0 ? prefix + label.slice(-maxTail) : label.slice(0, 31)
  }
  if (usedSheetNames && usedSheetNames.has(sheetName)) {
    const suffix = `_${key}`
    const baseLen = Math.max(0, 31 - suffix.length)
    sheetName = `${sheetName.slice(0, baseLen)}${suffix}`.slice(0, 31)
    let counter = 2
    while (usedSheetNames.has(sheetName)) {
      const dedupeSuffix = `_${key}_${counter}`
      const dedupeBaseLen = Math.max(0, 31 - dedupeSuffix.length)
      sheetName = `${label.slice(0, dedupeBaseLen)}${dedupeSuffix}`.slice(0, 31)
      counter += 1
    }
  }
  if (usedSheetNames) {
    usedSheetNames.add(sheetName)
  }
  return sheetName
}

const createWorkbookBuffer = async (data, gameId = config.currentGame, i18nBundle = null) => {
  if (!data || !data.result || !data.result.size) {
    throw new Error('数据为空')
  }
  const activeI18n = i18nBundle || i18n.forGame(gameId, config.lang)
  const { header, customFont, wish2 } = activeI18n.excel
  const rankLabels = activeI18n.ui.data
  const typeMap = getGachaType(data.lang, gameId)
  const workbook = new ExcelJS.Workbook()
  const isZzz = gameId === 'zzz'
  const isBeyond = gameId === 'beyond'
  const isBh3 = gameId === 'bh3'
  const isBlindBox = gameId === 'starrail_blindbox'
  const adapter = getGameAdapter(gameId)
  const usedSheetNames = new Set()

  for (const [key, value] of data.result) {
    const rawName = (typeMap && typeMap.get(key)) || (data.typeMap && data.typeMap.get(key)) || `Pool_${key}`
    const sheetName = getSheetName(rawName, key, usedSheetNames)

    const sheet = workbook.addWorksheet(sheetName, { views: [{ state: 'frozen', ySplit: 1 }] })
    const wideLayout = isBeyond || isBh3 || isBlindBox
    let width = wideLayout ? [24, 24, 14, 12, 8, 8, 20] : [24, 14, 8, 8, 8, 8, 8]
    if (!data.lang || !data.lang.includes('zh-')) {
      width = wideLayout ? [24, 32, 20, 14, 12, 12, 24] : [24, 32, 16, 12, 12, 12, 8]
    }
    const excelKeys = ['time', 'name', 'type', 'rank', 'total', 'pity', 'remark']
    sheet.columns = excelKeys.map((colKey, index) => ({
      header: header[colKey],
      key: colKey,
      width: width[index]
    }))

    const logs = cloneDeep(value)
    let total = 0
    let pity = 0
    const rows = []
    const rowRanks = []

    for (const log of logs) {
      total += 1
      pity += 1

      if (Array.isArray(log)) {
        const rankNum = parseInt(log[3], 10)
        const gachaType = log[4]
        const row = [log[0], log[1], log[2], rankNum, total, pity]
        if (gameId === 'genshin' && key === '301' && gachaType === '400') {
          row.push(wish2)
        }
        rows.push(row)
        rowRanks.push(rankNum)
        if (rankNum === 5) {
          pity = 0
        }
      } else {
        const rankStr = String(log.rank_type)
        const rankNum = parseInt(rankStr, 10) || rankStr
        const itemName = log.item_name || log.name || ''
        let displayRank = (isBeyond || isBlindBox) ? rankNum : rankStr
        if (isZzz) {
          if (rankStr === '2') displayRank = rankLabels.star2
          else if (rankStr === '3') displayRank = rankLabels.star3
          else displayRank = rankLabels.star4
        } else if (isBh3) {
          if (rankStr === '5') displayRank = rankLabels.star5 || '5'
          else if (rankStr === '4') displayRank = rankLabels.star4 || '4'
          else displayRank = rankLabels.star3 || '3'
        }
        const row = [log.time, itemName, log.item_type || '', displayRank, total, pity]
        if (isBeyond && key === '2000') {
          const opType = String(log.op_gacha_type || log.gacha_type || '')
          if (opType && opType !== '2000') {
            const subLabel = adapter.getSubPoolLabel?.(opType, data.lang || config.lang)
            if (subLabel) {
              row.push(subLabel)
            }
          }
        } else if (isBlindBox && log.blind_box_sub_rarity) {
          const subLabel = adapter.getSubRarityLabel?.(log.blind_box_sub_rarity, data.lang || config.lang)
          if (subLabel) {
            row.push(subLabel)
          }
        } else if (isBh3 && log.raw_content) {
          row.push(log.raw_content)
        }
        rows.push(row)
        rowRanks.push(rankStr)
        if (
          (isZzz && rankStr === '4') ||
          (isBeyond && ((key === '1000' && rankStr === '4') || (key !== '1000' && rankStr === '5'))) ||
          (!isZzz && !isBeyond && rankStr === '5')
        ) {
          pity = 0
        }
      }
    }

    sheet.addRows(rows)

    const cols = ['A', 'B', 'C', 'D', 'E', 'F', 'G']
    cols.forEach((v) => {
      const cell = sheet.getCell(`${v}1`)
      styleCellBorderAndFill(cell, 'ffdbd7d3')
      cell.font = {
        name: customFont,
        color: { argb: 'ff757575' },
        bold: true
      }
    })

    const rankColorMap = isZzz
      ? { 2: 'ff8e8e8e', 3: 'ffa256e1', 4: 'ffbd6932' }
      : isBeyond
        ? { 2: 'ff8e8e8e', 3: key === '1000' ? 'ff5470c6' : 'ff8e8e8e', 4: 'ffa256e1', 5: 'ffbd6932' }
        : { 3: 'ff8e8e8e', 4: 'ffa256e1', 5: 'ffbd6932' }
    const lowestRank = (isZzz || (isBeyond && key === '1000')) ? '2' : '3'

    rowRanks.forEach((rankVal, i) => {
      cols.forEach((c) => {
        const cell = sheet.getCell(`${c}${i + 2}`)
        styleCellBorderAndFill(cell, 'ffebebeb')
        cell.font = {
          name: customFont,
          color: { argb: rankColorMap[rankVal] || 'ff333333' },
          bold: String(rankVal) !== lowestRank
        }
      })
    })
  }

  addRawSheet(workbook, data)
  return await workbook.xlsx.writeBuffer()
}

const start = async (gameId = config.currentGame) => {
  const { filePrefix, fileType } = i18n.forGame(gameId, config.lang).excel
  const { dataMap, current } = getData(gameId)
  const data = dataMap.get(String(current || ''))
  const buffer = await createWorkbookBuffer(data, gameId)
  const filePath = dialog.showSaveDialogSync({
    defaultPath: path.join(app.getPath('downloads'), `${filePrefix}_${data.uid}_${getTimeString()}`),
    filters: [
      { name: fileType, extensions: ['xlsx'] }
    ]
  })
  if (filePath) {
    await fs.ensureFile(filePath)
    await fs.writeFile(filePath, buffer)
  }
}

if (ipcMain) {
  ipcMain.handle('SAVE_EXCEL', async () => {
    await start(config.currentGame)
  })
}

module.exports = {
  getSheetName,
  createWorkbookBuffer,
  addRawSheet,
  start
}
