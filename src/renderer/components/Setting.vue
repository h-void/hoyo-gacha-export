<template>
  <div
    v-if="i18n"
    role="dialog"
    aria-modal="true"
    aria-labelledby="setting-dialog-title"
    class="bg-white py-4 px-6 w-screen h-screen fixed inset-0 overflow-y-auto z-50"
  >
    <div class="flex content-center items-center mb-4 justify-between">
      <h3 id="setting-dialog-title" class="text-lg font-medium">{{text.title}} — {{gameLabel}}</h3>
      <el-button icon="close" :aria-label="text.title" @click="closeSetting" plain circle type="default" class="w-8 h-8 shadow-md focus:shadow-none focus-visible:outline-2 focus-visible:outline-blue-500 fixed top-4 right-6"></el-button>
    </div>
    <el-form :model="settingForm" label-width="135px">
      <el-form-item :label="text.language">
        <el-select @change="saveLang" v-model="settingForm.lang" class="w-44!">
          <el-option v-for="item of data.langMap" :key="item[0]" :label="item[1]" :value="item[0]"></el-option>
        </el-select>
        <p class="text-gray-400 text-xs m-1.5">{{text.languageHint}}</p>
      </el-form-item>

      <el-form-item v-if="!isPendingGame" :label="text.logType">
        <el-radio-group @change="saveSetting" v-model.number="settingForm.logType">
          <el-radio-button :value="0">{{text.auto}}</el-radio-button>
          <el-radio-button :value="1">{{text.cnServer}}</el-radio-button>
          <el-radio-button :value="2">{{text.seaServer}}</el-radio-button>
          <el-radio-button v-if="(activeGame === 'genshin' || activeGame === 'beyond') && settingForm.lang === 'zh-cn'" :value="3">{{ui.button.cloud}}</el-radio-button>
        </el-radio-group>
        <p class="text-gray-400 text-xs m-1.5">{{text.logTypeHint}}</p>
      </el-form-item>

      <el-form-item :label="common.data">
        <el-button type="primary" plain @click="state.showDataDialog = true">{{common.dataManage}}</el-button>
        <p class="text-gray-400 text-xs m-1.5">{{text.dataManagerHint}}</p>
      </el-form-item>

      <el-form-item :label="text.uigfGenshinTitle || 'UIGF'">
        <div class="flex flex-wrap items-center gap-3">
          <el-checkbox v-model="settingForm.readableJSON" @change="saveSetting">{{ text.uigfReadable }}</el-checkbox>
          <el-button
            v-if="activeGame === 'genshin'"
            :loading="data.loadingUigf"
            size="small"
            plain
            type="success"
            @click="exportGenshinV30"
          >{{ text.uigf30Export }}</el-button>
        </div>
        <p class="text-gray-400 text-xs m-1.5 leading-normal">
          {{ text.UIGFHint || '' }}
          <a class="cursor-pointer text-blue-400" @click="openLink(`https://uigf.org/${settingForm.lang.startsWith('zh-') ? 'zh/' : 'en/'}`)">
            https://uigf.org/
          </a>
        </p>
      </el-form-item>

      <el-form-item :label="text.maskUid">
        <el-switch @change="saveSetting" v-model="settingForm.maskUid"></el-switch>
        <p class="text-gray-400 text-xs m-1.5">{{text.maskUidHint}}</p>
      </el-form-item>

      <el-form-item :label="text.autoUpdate">
        <el-switch @change="saveSetting" v-model="settingForm.autoUpdate"></el-switch>
      </el-form-item>

      <el-form-item v-if="hasHiddenPool" :label="text.hideHiddenPool">
        <el-switch @change="saveSetting" v-model="settingForm.hideHiddenPool"></el-switch>
      </el-form-item>

      <el-form-item v-if="!isPendingGame" :label="text.fetchFullHistory">
        <el-switch @change="saveSetting" v-model="settingForm.fetchFullHistory"></el-switch>
        <p class="text-gray-400 text-xs m-1.5">{{text.fetchFullHistoryHint}}</p>
      </el-form-item>

      <el-form-item :label="text.proxyMode">
        <template v-if="!isPendingGame">
          <el-switch @change="saveSetting" v-model="settingForm.proxyMode"></el-switch>
          <p class="text-gray-400 text-xs m-1.5">{{text.proxyModeHint}}</p>
        </template>
        <el-button class="focus:outline-none" @click="disableProxy">{{text.closeProxy}}</el-button>
        <p class="text-gray-400 text-xs m-1.5">{{text.closeProxyHint}}</p>
      </el-form-item>
    </el-form>

    <div class="border-t pt-4 mt-2 pb-6">
      <h3 class="text-base font-medium mb-2">{{about.title}}</h3>
      <p class="text-gray-700 text-xs font-medium">HoYo Gacha Export (hoyo-gacha-export) v{{version}}</p>
      <p class="text-gray-500 text-xs mt-1">{{text.idVersion}} — HSR v{{data.idVersions.starrail}} / ZZZ v{{data.idVersions.zzz}}</p>
      <p class="text-gray-600 text-xs mt-1">{{about.license}}</p>
      <p class="text-gray-600 text-xs mt-1">
        GitHub: <a @click="openLink('https://github.com/h-void/hoyo-gacha-export')" class="cursor-pointer text-blue-500 hover:underline">https://github.com/h-void/hoyo-gacha-export</a>
        · UIGF: <a @click="openLink('https://uigf.org/')" class="cursor-pointer text-blue-500 hover:underline">https://uigf.org/</a>
      </p>

      <div class="mt-3 p-3 bg-gray-50 rounded border border-gray-200 text-xs text-gray-600 space-y-1">
        <p class="font-medium text-gray-700">{{about.creditsTitle}}</p>
        <p>{{about.creditsIntro}}</p>
        <ul class="list-disc pl-5 space-y-0.5">
          <li>
            <a @click="openLink('https://github.com/biuuu/genshin-wish-export')" class="cursor-pointer text-blue-500 hover:underline">biuuu/genshin-wish-export</a>
            <span> (MIT, Copyright © 2021 biuuu)</span>
          </li>
          <li>
            <a @click="openLink('https://github.com/biuuu/star-rail-warp-export')" class="cursor-pointer text-blue-500 hover:underline">biuuu/star-rail-warp-export</a>
            <span> (MIT, Copyright © 2023 biuuu)</span>
          </li>
          <li>
            <a @click="openLink('https://github.com/earthjasonlin/zzz-signal-search-export')" class="cursor-pointer text-blue-500 hover:underline">earthjasonlin/zzz-signal-search-export</a>
            <span> (MIT, Copyright © 2024 earthjasonlin)</span>
          </li>
          <li>
            <a @click="openLink('https://github.com/Scighost/Starward')" class="cursor-pointer text-blue-500 hover:underline">Scighost/Starward</a>
            <span> (MIT — Miliastra Wonderland & UIGF v4.2 reference)</span>
          </li>
          <li>
            <a @click="openLink('https://github.com/GoneTone/genshin-impact-wish-gacha-analyzer')" class="cursor-pointer text-blue-500 hover:underline">GoneTone/genshin-impact-wish-gacha-analyzer</a>
            <span> (MIT — Ode pity & UID probing reference)</span>
          </li>
          <li>
            <a @click="openLink('https://github.com/Neroliu/BBBUID')" class="cursor-pointer text-blue-500 hover:underline">Neroliu/BBBUID</a>
            <span> &amp; </span>
            <a @click="openLink('https://github.com/YUYUYUYU2147/HoYoGet-Plugin')" class="cursor-pointer text-blue-500 hover:underline">YUYUYUYU2147/HoYoGet-Plugin</a>
            <span> (Honkai Impact 3rd bh3_self_help_query reference)</span>
          </li>
        </ul>
      </div>
    </div>

    <el-dialog v-model="state.showDataDialog" :title="common.dataManage" width="90%">
      <el-table :data="gachaDataInfo" border stripe max-height="360">
        <el-table-column :label="common.game" width="120">
          <template #default="scope">
            <el-tag size="small" :type="gameTagType(scope.row.game)">{{ getParentGameLabel(scope.row.game) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column :label="common.type" width="135">
          <template #default="scope">
            <el-tag size="small" effect="plain" type="info">{{ getModeLabel(scope.row.game) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column property="uid" label="UID" width="130">
          <template #default="scope">
            {{ formatMaskedUid(scope.row.uid, settingForm.maskUid) }}
          </template>
        </el-table-column>
        <el-table-column property="time" :label="common.updateTime">
          <template #default="scope">
            {{ new Date(scope.row.time).toLocaleString() }}
          </template>
        </el-table-column>
        <el-table-column property="deleted" :label="common.status" width="100">
          <template #default="scope">
            <el-tag type="info" size="small" v-if="scope.row.deleted">{{common.deleted}}</el-tag>
            <el-tag type="success" size="small" v-else>{{common.normal}}</el-tag>
          </template>
        </el-table-column>
        <el-table-column property="deleted" :label="common.action" width="100">
          <template #default="scope">
            <el-tooltip :content="scope.row.deleted ? common.restore : common.delete" placement="top">
              <el-button :loading="state.dataActionLoading" size="small" icon="refresh" plain type="success" @click="deleteData(scope.row.uid, false, scope.row.game)" v-if="scope.row.deleted"></el-button>
              <el-button :loading="state.dataActionLoading" size="small" icon="delete" plain type="danger" @click="deleteData(scope.row.uid, true, scope.row.game)" v-else></el-button>
            </el-tooltip>
          </template>
        </el-table-column>
      </el-table>
    </el-dialog>
  </div>
</template>

<script setup>
const { ipcRenderer, shell } = window.require('electron')
import gameCatalog from '../../games/catalog.json'
import starrailIdJson from '../../games/starrail/idJson.json'
import zzzIdJson from '../../games/zzz/idJson.json'
import { version } from '../../../package.json'
import { reactive, onMounted, onBeforeUnmount, computed, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { formatMaskedUid } from '../utils'

const emit = defineEmits(['close', 'changeLang', 'changeConfig', 'refreshData'])

const props = defineProps({
  i18n: Object,
  gachaDataInfo: Array,
  activeGame: {
    type: String,
    default: 'genshin'
  },
  visible: {
    type: Boolean,
    default: false
  }
})

const PENDING_GAMES = new Set(['petitplanet', 'nexusanima'])
const HIDDEN_POOL_GAMES = new Set(['genshin', 'starrail', 'zzz', 'beyond', 'bh3'])
const ADAPTER_TO_PARENT_ID = {}
const ADAPTER_TO_MODE_KEY = {}
for (const entry of gameCatalog) {
  for (const mode of entry.modes) {
    ADAPTER_TO_PARENT_ID[mode.id] = entry.id
    ADAPTER_TO_MODE_KEY[mode.id] = mode.modeKey
  }
}

const data = reactive({
  langMap: new Map(),
  loadingUigf: false,
  idVersions: {
    starrail: starrailIdJson.version,
    zzz: zzzIdJson.version
  }
})

const settingForm = reactive({
  lang: 'zh-cn',
  logType: 0,
  proxyMode: false,
  autoUpdate: true,
  fetchFullHistory: false,
  hideHiddenPool: false,
  readableJSON: false,
  maskUid: false
})

const state = reactive({
  showDataDialog: false,
  dataActionLoading: false
})

const ui = computed(() => props.i18n.ui)
const common = computed(() => props.i18n.ui.common)
const text = computed(() => props.i18n.ui.setting)
const about = computed(() => props.i18n.ui.about)

const getParentGameLabel = (adapterId) => {
  const parentId = ADAPTER_TO_PARENT_ID[adapterId] || adapterId
  return props.i18n.ui.game[parentId] || parentId
}

const getModeLabel = (adapterId) => {
  const modeKey = ADAPTER_TO_MODE_KEY[adapterId]
  return (modeKey && props.i18n.ui.gameType?.[modeKey]) || adapterId
}

const gameLabel = computed(() => `${getParentGameLabel(props.activeGame)} · ${getModeLabel(props.activeGame)}`)
const isPendingGame = computed(() => PENDING_GAMES.has(props.activeGame))
const hasHiddenPool = computed(() => HIDDEN_POOL_GAMES.has(props.activeGame))

const loadIdVersions = async () => {
  try {
    const versions = await ipcRenderer.invoke('GET_ID_MAP_VERSIONS')
    if (versions?.starrail?.version) {
      data.idVersions.starrail = versions.starrail.version
    }
    if (versions?.zzz?.version) {
      data.idVersions.zzz = versions.zzz.version
    }
  } catch (e) {
    // Keep bundled version fallback
  }
}

const loadConfig = async () => {
  const config = await ipcRenderer.invoke('GET_CONFIG')
  if (config) {
    Object.assign(settingForm, config)
  }
}

watch(() => [props.activeGame, props.visible], () => {
  loadConfig()
  if (props.visible) {
    loadIdVersions()
  }
})

const saveSetting = async () => {
  const keys = ['lang', 'logType', 'proxyMode', 'autoUpdate', 'fetchFullHistory', 'hideHiddenPool', 'readableJSON', 'maskUid']
  for (const key of keys) {
    await ipcRenderer.invoke('SAVE_CONFIG', [key, settingForm[key]])
  }
  emit('changeConfig')
}

const saveLang = async () => {
  await saveSetting()
  emit('changeLang')
}

const closeSetting = () => emit('close')

const handleKeyDown = (event) => {
  if (event.key === 'Escape' && props.visible && !state.showDataDialog) {
    closeSetting()
  }
}

const disableProxy = async () => {
  await ipcRenderer.invoke('DISABLE_PROXY')
}

const openLink = (link) => shell.openExternal(link)

const gameTagType = (game) => {
  const parentId = ADAPTER_TO_PARENT_ID[game] || game
  if (parentId === 'starrail') return 'warning'
  if (parentId === 'zzz') return 'success'
  if (parentId === 'bh3') return 'danger'
  if (PENDING_GAMES.has(parentId)) return 'info'
  return ''
}

const exportGenshinV30 = async () => {
  data.loadingUigf = true
  try {
    await ipcRenderer.invoke('EXPORT_UIGF_JSON', null, '3.0')
    ElMessage.success(props.i18n.ui.uigf.exportSuccess)
  } catch (e) {
    ElMessage.error(e.message || String(e))
  } finally {
    data.loadingUigf = false
  }
}

const deleteData = async (uid, action, gameId) => {
  state.dataActionLoading = true
  await ipcRenderer.invoke('DELETE_DATA', uid, action, gameId)
  state.dataActionLoading = false
  emit('refreshData')
}

onMounted(async () => {
  window.addEventListener('keydown', handleKeyDown)
  data.langMap = await ipcRenderer.invoke('LANG_MAP')
  await loadConfig()
  await loadIdVersions()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeyDown)
})
</script>

<style>
.el-form-item__label {
  line-height: normal !important;
  position: relative;
  top: 6px;
}
.el-form-item__content {
  flex-direction: column;
  align-items: start !important;
}
.el-form-item--default {
  margin-bottom: 14px !important;
}
</style>
