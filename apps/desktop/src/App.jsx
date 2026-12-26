import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import {
  Smartphone,
  Globe,
  Shield,
  Terminal,
  BookOpen,
  Play,
  Square,
  Plus,
  RefreshCw,
  Copy,
  Check,
  Trash2,
  FolderOpen,
  Archive,
  X,
  LayoutGrid,
  Package,
  Cpu,
  FileText,
  Lock,
  Eye,
  EyeOff,
  Cable,
  Cookie,
} from 'lucide-react';
import PhoneTable from './components/PhoneTable';
import PhoneModal from './components/PhoneModal';
import SyncPanel from './components/SyncPanel';
import ApkCatalog from './components/ApkCatalog';
import RemoteDrawer from './components/RemoteDrawer';

const I18N = {
  vi: {
    phones: 'Điện thoại Android',
    sync: 'Đồng bộ & Xếp lưới',
    apps: 'Kho APK',
    profiles: 'Hồ sơ Trình duyệt',
    proxies: 'Quản lý Proxy',
    vm: 'Môi trường QEMU / VM',
    logs: 'Nhật ký hệ thống',
    api: 'Local API & MCP',
    docs: 'Tài liệu API',
    openFolder: 'Mở thư mục dữ liệu',
    tokenWarn:
      'Lưu ý: File cấu hình lưu API key dạng văn bản thuần; không chia sẻ. claude.ai và Claude Desktop không gọi được 127.0.0.1.',
    regenToken: 'Tạo lại Token',
    copyMcp: 'Sao chép MCP Config',
    copied: 'Đã chép!',
  },
  en: {
    phones: 'Android Phones',
    sync: 'Window Sync',
    apps: 'APK Catalog',
    profiles: 'Browser Profiles',
    proxies: 'Proxies',
    vm: 'QEMU / VM Env',
    logs: 'Audit Logs',
    api: 'Local API & MCP',
    docs: 'API Docs',
    openFolder: 'Open Data Folder',
    tokenWarn:
      'Copy includes the real API key. Configuration files store the key in plain text; do not share. claude.ai and Claude Desktop cannot call 127.0.0.1.',
    regenToken: 'Regenerate Token',
    copyMcp: 'Copy MCP Config',
    copied: 'Copied!',
  },
};

export default function App() {
  const [lang, setLang] = useState('vi');
  const [tab, setTab] = useState('phones');
  const [phones, setPhones] = useState([]);
  const [presets, setPresets] = useState([]);
  const [profiles, setProfiles] = useState([]);
  const [proxies, setProxies] = useState([]);
  const [apps, setApps] = useState([]);
  const [adbDevices, setAdbDevices] = useState([]);
  const [windows, setWindows] = useState([]);
  const [liveSync, setLiveSync] = useState({ enabled: false, master_serial: '', slave_serials: [], humanize: true, active_frames: [] });
  const [vmStatus, setVmStatus] = useState(null);
  const [luksInfo, setLuksInfo] = useState(null);
  const [logs, setLogs] = useState([]);
  const [cdpMap, setCdpMap] = useState({});
  const [aiCfg, setAiCfg] = useState({ base_url: '', model: '', api_key: '', configured: false, has_api_key: false });
  const [apiInfo, setApiInfo] = useState({ port: 51790, token: '', dataRoot: '', mcpConfig: {} });
  const [toast, setToast] = useState(null);
  const [copiedKey, setCopiedKey] = useState('');
  const [busyId, setBusyId] = useState('');

  // Table Filters & Selection
  const [selectedIds, setSelectedIds] = useState([]);
  const [search, setSearch] = useState('');
  const [folderFilter, setFolderFilter] = useState('');
  const [statusFilter, setStatusFilter] = useState('');

  // Modals
  const [modalState, setModalState] = useState(null); // { mode: 'create'|'edit', phone?: ... }
  const [showNewProfile, setShowNewProfile] = useState(false);
  const [newProfile, setNewProfile] = useState({ name: '', folder: 'default', proxy: '' });
  const [showNewProxy, setShowNewProxy] = useState(false);
  const [newProxy, setNewProxy] = useState({
    name: '',
    protocol: 'http',
    host: '127.0.0.1',
    port: '8080',
    username: '',
    password: '',
  });
  const [proxyStatus, setProxyStatus] = useState({});

  // Remote Drawer
  const [activePhone, setActivePhone] = useState(null);
  const [screenshot, setScreenshot] = useState('');
  const [deviceInfo, setDeviceInfo] = useState(null);
  const [identityInfo, setIdentityInfo] = useState(null);
  const [inputText, setInputText] = useState('');
  const [inputUrl, setInputUrl] = useState('https://google.com');
  const [humanMode, setHumanMode] = useState(true);

  const t = I18N[lang];
  const notify = (type, text) => setToast({ type, text });

  useEffect(() => {
    if (!toast) return;
    const tm = setTimeout(() => setToast(null), 4500);
    return () => clearTimeout(tm);
  }, [toast]);

  const loadAll = async () => {
    try {
      const [ph, ps, pr, px, ap, apkList, devs, wins, lsync, vm, luks, logRows, ai] = await Promise.all([
        invoke('phones_list'),
        invoke('phone_presets'),
        invoke('profiles_list'),
        invoke('proxies_list'),
        invoke('api_settings'),
        invoke('phone_apps_list'),
        invoke('adb_devices').catch(() => []),
        invoke('sync_windows').catch(() => []),
        invoke('sync_live_get').catch(() => ({ enabled: false, master_serial: '', slave_serials: [], humanize: true, active_frames: [] })),
        invoke('vm_environment_status').catch(() => null),
        invoke('vm_luks_status').catch(() => null),
        invoke('logs_list', { limit: 150 }).catch(() => []),
        invoke('ai_config_get').catch(() => null),
      ]);
      setPhones(ph);
      setPresets(ps);
      setProfiles(pr);
      setProxies(px);
      setApiInfo(ap);
      setApps(apkList || []);
      setAdbDevices(devs || []);
      setWindows(wins || []);
      if (lsync) setLiveSync(lsync);
      setVmStatus(vm);
      setLuksInfo(luks);
      setLogs(logRows || []);
      if (ai) setAiCfg((prev) => ({ ...prev, ...ai, api_key: '' }));
    } catch (err) {
      notify('error', String(err));
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  const hasBootingPhone = phones.some((p) => p.state === 'booting');
  useEffect(() => {
    if (tab !== 'phones' && tab !== 'sync' && !hasBootingPhone) return;
    const pollMs = hasBootingPhone ? 750 : 2500;
    const interval = setInterval(() => {
      invoke('phones_list').then(setPhones).catch(() => {});
      if (tab === 'sync') {
        invoke('sync_windows').then((w) => setWindows(w || [])).catch(() => {});
        invoke('sync_live_get').then((ls) => ls && setLiveSync(ls)).catch(() => {});
      }
    }, pollMs);
    return () => clearInterval(interval);
  }, [tab, hasBootingPhone]);

  // Phone Actions
  const handleSaveCreatePhone = async (payload) => {
    setBusyId('create-phone');
    try {
      const created = await invoke('phone_create', {
        name: payload.name.trim() || `POCO-F6-${phones.length + 1}`,
        preset: payload.preset,
        platform: payload.platform,
        runtime: payload.runtime,
        adbSerial: payload.runtime === 'adb' ? payload.adb_serial.trim() : '',
        country: payload.country,
        proxy: payload.proxy,
        proxyRotation: payload.proxy_rotation,
        folder: payload.folder,
        tags: payload.tags,
        notes: payload.notes,
        armMode: payload.arm_mode,
        uptimeDays: payload.uptime_days,
      });
      setModalState(null);
      if (payload.autoStart) {
        await invoke('phone_start', { id: created.id });
        notify('success', `Đã tạo và khởi chạy máy "${created.name}".`);
      } else {
        notify('success', `Đã tạo máy "${created.name}".`);
      }
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi tạo/khởi chạy máy: ${err}`);
    } finally {
      setBusyId('');
    }
  };

  const handleSaveEditPhone = async (id, payload) => {
    try {
      await invoke('phone_update', {
        id,
        meta: {
          name: payload.name,
          preset: payload.preset,
          country: payload.country,
          locale: payload.locale,
          timezone: payload.timezone,
          carrier: payload.carrier,
          proxy: payload.proxy,
          proxy_rotation: payload.proxy_rotation,
          folder: payload.folder,
          tags: payload.tags,
          notes: payload.notes,
          gps_lat: payload.gps_lat,
          gps_lon: payload.gps_lon,
          arm_mode: payload.arm_mode,
          uptime_days: payload.uptime_days,
        },
      });
      setModalState(null);
      notify('success', 'Đã lưu cấu hình điện thoại.');
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi lưu cấu hình: ${err}`);
    }
  };

  const handleTogglePhone = async (p) => {
    setBusyId(p.id);
    try {
      const isActive = p.state === 'running' || p.state === 'booting';
      await invoke(isActive ? 'phone_stop' : 'phone_start', { id: p.id });
      notify('success', isActive ? `Đã dừng "${p.name}".` : `Đang khởi chạy "${p.name}"...`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  const handleOpenScreen = async (p) => {
    if (p.runtime !== 'adb' && p.state === 'stopped') {
      notify('error', `Máy "${p.name}" đang dừng. Hãy bấm nút "Mở" trước rồi đợi ~15-20 giây để màn hình tự bật lên.`);
      return;
    }
    try {
      await invoke('phone_open_screen', { id: p.id });
      notify('success', `Đã mở cửa sổ màn hình cho "${p.name}".`);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleDeletePhone = async (p) => {
    setBusyId(p.id);
    try {
      await invoke('phone_delete', { id: p.id });
      setSelectedIds((prev) => prev.filter((x) => x !== p.id));
      if (activePhone?.id === p.id) setActivePhone(null);
      notify('success', `Đã xóa "${p.name}".`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  const handleBatchAction = async (action) => {
    if (selectedIds.length === 0) return;
    try {
      const n = await invoke('phones_batch_action', { ids: selectedIds, action });
      notify('success', `Đã thực hiện "${action}" trên ${n} máy.`);
      if (action === 'delete') setSelectedIds([]);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleAttachAdb = async (dev) => {
    try {
      await invoke('phone_create', {
        name: dev.model || dev.serial,
        preset: 'poco-f6',
        runtime: 'adb',
        adbSerial: dev.serial,
        country: 'VN',
        proxy: '',
      });
      notify('success', `Đã gắn thiết bị ${dev.serial}.`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleFollowNetwork = async (id) => {
    try {
      const updated = await invoke('phone_follow_network', { id });
      notify('success', `Đã khớp vùng: ${updated.country} (${updated.timezone})`);
      await loadAll();
      setModalState(null);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleApplyGps = async (id, lat, lon) => {
    try {
      await invoke('phone_set_gps', { id, lat, lon });
      notify('success', `Đã đặt GPS (${lat}, ${lon}).`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleNewIdentity = async (id) => {
    try {
      const res = await invoke('phone_new_identity', { id });
      setIdentityInfo(res);
      notify('success', `Đã đổi danh tính mới (IMEI: ${res.imei}).`);
      await loadAll();
      return res;
    } catch (err) {
      notify('error', String(err));
      return null;
    }
  };

  const handleApplyIdentityLive = async (id) => {
    setBusyId(id);
    try {
      const serial = await invoke('phone_apply_identity', { id });
      notify('success', `Đã áp dụng danh tính Android 15 + SIM vào máy đang chạy (${serial}).`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  const handleRotateProxy = async (id) => {
    try {
      const updated = await invoke('phone_rotate_proxy', { id });
      notify('success', `Đã xoay sang Proxy: ${updated.proxy}`);
      await loadAll();
      return updated;
    } catch (err) {
      notify('error', String(err));
      return null;
    }
  };

  const handleFetchCdp = async (profileId) => {
    try {
      const info = await invoke('profile_automation', { id: profileId });
      setCdpMap((prev) => ({ ...prev, [profileId]: info }));
      if (info.ws_endpoint) {
        navigator.clipboard?.writeText(info.ws_endpoint);
        notify('success', `CDP :${info.cdp_port} — Đã copy ws_endpoint cho Playwright!`);
      } else {
        notify('success', `CDP đang chạy tại http://127.0.0.1:${info.cdp_port}`);
      }
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleCopyCookies = async (srcId) => {
    const others = profiles.filter((p) => p.id !== srcId);
    if (others.length === 0) {
      notify('error', 'Cần ít nhất 2 hồ sơ trình duyệt để chép Cookie.');
      return;
    }
    try {
      const dst = others[0];
      const res = await invoke('profile_copy_cookies', { srcId, dstId: dst.id });
      notify('success', `Đã chép ${res.count} cookie (${res.mode}) sang hồ sơ "${dst.name}".`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleVerifyLuksPipe = async () => {
    setBusyId('luks-verify');
    try {
      await invoke('vm_luks_verify_pipe');
      notify('success', 'QEMU đã mở khóa LUKS AES-256-XTS qua Windows Named Pipe thành công!');
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi kiểm tra LUKS Named Pipe: ${err}`);
    } finally {
      setBusyId('');
    }
  };

  const handleSaveAiConfig = async (e) => {
    e.preventDefault();
    try {
      await invoke('ai_config_set', {
        baseUrl: aiCfg.base_url,
        model: aiCfg.model,
        apiKey: aiCfg.api_key || null,
      });
      notify('success', 'Đã lưu cấu hình AI Provider thật.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleCreateLuksOverlay = async () => {
    setBusyId('luks-create');
    try {
      const info = await invoke('vm_luks_create', { sizeMb: 64 });
      setLuksInfo(info);
      notify('success', `Đã tạo ổ đĩa mã hóa LUKS AES-256-XTS tại ${info.path}`);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  // Remote Drawer
  const refreshControlData = async (phoneId) => {
    setBusyId('control-refresh');
    try {
      const [shot, info] = await Promise.all([
        invoke('adb_screenshot', { id: phoneId }),
        invoke('adb_info', { id: phoneId }),
      ]);
      setScreenshot(`data:image/png;base64,${shot}`);
      setDeviceInfo(info);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  const handleTapPixel = async (x, y) => {
    if (!activePhone) return;
    try {
      if (humanMode) {
        await invoke('adb_human_tap', { id: activePhone.id, x, y });
      } else {
        await invoke('adb_tap', { id: activePhone.id, x, y });
      }
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleSwipePixels = async (x1, y1, x2, y2, durationMs) => {
    if (!activePhone) return;
    try {
      await invoke('adb_human_swipe', { id: activePhone.id, x1, y1, x2, y2, durationMs });
      setTimeout(() => refreshControlData(activePhone.id), 550);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleLongPressPixel = async (x, y, holdMs) => {
    if (!activePhone) return;
    try {
      await invoke('adb_human_long_press', { id: activePhone.id, x, y, holdMs });
      setTimeout(() => refreshControlData(activePhone.id), 500);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handlePinchPixels = async (cx, cy, startDist, endDist, durationMs) => {
    if (!activePhone) return;
    try {
      await invoke('adb_human_pinch', { id: activePhone.id, cx, cy, startDist, endDist, durationMs });
      setTimeout(() => refreshControlData(activePhone.id), 550);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleSendKey = async (key) => {
    if (!activePhone) return;
    try {
      await invoke('adb_key', { id: activePhone.id, key });
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleSendText = async (e) => {
    e.preventDefault();
    if (!activePhone || !inputText.trim()) return;
    try {
      if (humanMode) {
        await invoke('adb_human_text', { id: activePhone.id, text: inputText });
      } else {
        await invoke('adb_text', { id: activePhone.id, text: inputText });
      }
      setInputText('');
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleOpenUrl = async (e) => {
    e.preventDefault();
    if (!activePhone || !inputUrl.trim()) return;
    try {
      await invoke('adb_open_url', { id: activePhone.id, url: inputUrl.trim() });
      setTimeout(() => refreshControlData(activePhone.id), 900);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleInstallSingleApk = async () => {
    if (!activePhone) return;
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: 'Android APK', extensions: ['apk'] }],
    });
    if (!selected || typeof selected !== 'string') return;
    setBusyId('apk');
    try {
      const res = await invoke('adb_install_apk', { id: activePhone.id, apkPath: selected });
      notify('success', `Cài APK thành công: ${res || 'OK'}`);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  // APK Catalog
  const handleAddApkToCatalog = async () => {
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: 'Android APK', extensions: ['apk'] }],
    });
    if (!selected || typeof selected !== 'string') return;
    try {
      await invoke('phone_app_add', { apkPath: selected });
      notify('success', 'Đã thêm APK vào kho.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleInstallManyApk = async (appId, targetIds) => {
    if (!targetIds || targetIds.length === 0) return;
    setBusyId(appId);
    try {
      const ok = await invoke('phone_app_install_many', { appId, phoneIds: targetIds });
      notify('success', `Đã cài APK thành công lên ${ok}/${targetIds.length} máy.`);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  // Window Sync & Real-Time Live Mirror Sync
  const handleArrangeWindows = async (cols = 3) => {
    try {
      const n = await invoke('sync_arrange', { columns: cols });
      notify('success', n > 0 ? `Đã xếp lưới ${n} cửa sổ đúng tỷ lệ.` : 'Không có cửa sổ AndroidHub nào đang mở.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleSetLiveSync = async (cfg) => {
    try {
      const next = await invoke('sync_live_set', {
        enabled: cfg.enabled,
        masterSerial: cfg.master_serial,
        slaveSerials: cfg.slave_serials,
        humanize: cfg.humanize,
      });
      setLiveSync(next);
      notify(
        'success',
        next.enabled
          ? `Đã bật đồng bộ trực tiếp → ${next.slave_serials.length} máy phụ.`
          : 'Đã tắt đồng bộ trực tiếp.'
      );
      invoke('sync_windows').then((w) => setWindows(w || [])).catch(() => {});
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleSyncAction = async (action, value) => {
    if (selectedIds.length === 0) {
      notify('error', 'Hãy tick chọn ít nhất 1 máy để đồng bộ.');
      return;
    }
    try {
      const ok = await invoke('sync_action', { phoneIds: selectedIds, action, value });
      notify('success', `Đã gửi lệnh "${action}" tới ${ok}/${selectedIds.length} máy.`);
    } catch (err) {
      notify('error', String(err));
    }
  };

  // Browser Profiles & Proxies
  const handleAddProfile = async (e) => {
    e.preventDefault();
    try {
      await invoke('profile_create', {
        name: newProfile.name.trim() || `Profile-${profiles.length + 1}`,
        folder: newProfile.folder.trim() || 'default',
        proxy: newProfile.proxy,
      });
      setShowNewProfile(false);
      setNewProfile({ name: '', folder: 'default', proxy: '' });
      notify('success', 'Đã tạo hồ sơ trình duyệt.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleAddProxy = async (e) => {
    e.preventDefault();
    try {
      await invoke('proxy_add', {
        name: newProxy.name.trim() || `Proxy-${proxies.length + 1}`,
        protocol: newProxy.protocol,
        host: newProxy.host.trim(),
        port: Number(newProxy.port) || 8080,
        username: newProxy.username.trim(),
        password: newProxy.password,
      });
      setShowNewProxy(false);
      setNewProxy({ name: '', protocol: 'http', host: '127.0.0.1', port: '8080', username: '', password: '' });
      notify('success', 'Đã thêm Proxy.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleCheckProxy = async (px) => {
    setBusyId(px.id);
    try {
      const res = await invoke('proxy_check', { id: px.id });
      setProxyStatus((prev) => ({ ...prev, [px.id]: res }));
      notify(res.ok ? 'success' : 'error', res.detail);
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusyId('');
    }
  };

  const copyText = (key, text) => {
    navigator.clipboard?.writeText(text);
    setCopiedKey(key);
    setTimeout(() => setCopiedKey(''), 2000);
  };

  const navItems = [
    { id: 'phones', label: t.phones, icon: Smartphone, count: phones.length },
    { id: 'sync', label: t.sync, icon: LayoutGrid, count: windows.length },
    { id: 'apps', label: t.apps, icon: Package, count: apps.length },
    { id: 'profiles', label: t.profiles, icon: Globe, count: profiles.length },
    { id: 'proxies', label: t.proxies, icon: Shield, count: proxies.length },
    { id: 'vm', label: t.vm, icon: Cpu },
    { id: 'logs', label: t.logs, icon: FileText, count: logs.length },
    { id: 'api', label: t.api, icon: Terminal },
    { id: 'docs', label: t.docs, icon: BookOpen },
  ];

  return (
    <div className="flex h-screen bg-slate-950 text-slate-100 overflow-hidden">
      {/* Sidebar */}
      <aside className="w-60 shrink-0 border-r border-slate-800/80 bg-slate-900/75 p-3.5 flex flex-col justify-between">
        <div>
          <div className="flex items-center justify-between mb-5 px-2">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-lg bg-emerald-500/20 border border-emerald-500/40 flex items-center justify-center text-emerald-400">
                <Smartphone className="w-4 h-4" />
              </div>
              <div>
                <h1 className="text-sm font-bold tracking-tight text-white">AndroidHub</h1>
                <p className="text-[11px] text-slate-400">v0.4.11 • Local-First</p>
              </div>
            </div>
            <button
              onClick={() => setLang(lang === 'vi' ? 'en' : 'vi')}
              className="px-2 py-0.5 text-[11px] font-semibold rounded bg-slate-800 hover:bg-slate-700 text-slate-200 uppercase"
            >
              {lang}
            </button>
          </div>
          <nav className="space-y-1">
            {navItems.map((item) => {
              const Icon = item.icon;
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => setTab(item.id)}
                  className={`w-full flex items-center justify-between px-3 py-2 rounded-lg text-xs font-medium transition ${
                    active
                      ? 'bg-emerald-500/15 text-emerald-400 border border-emerald-500/30'
                      : 'text-slate-300 hover:bg-slate-800/70 border border-transparent'
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <Icon className="w-4 h-4" />
                    {item.label}
                  </span>
                  {typeof item.count === 'number' && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-800 text-slate-400">
                      {item.count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        <div className="space-y-2 pt-3 border-t border-slate-800/80">
          <div className="flex items-center gap-2 px-2 text-[11px] text-slate-400">
            <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
            API: 127.0.0.1:{apiInfo.port}
          </div>
          <button
            onClick={() => invoke('open_data_folder')}
            className="w-full flex items-center justify-center gap-2 px-3 py-1.5 rounded-lg bg-slate-800/80 hover:bg-slate-800 text-xs text-slate-300"
          >
            <FolderOpen className="w-3.5 h-3.5" /> {t.openFolder}
          </button>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-auto p-5 relative">
        {toast && (
          <div
            className={`fixed top-4 right-4 z-50 flex items-center gap-3 px-4 py-3 rounded-xl border text-xs shadow-xl backdrop-blur ${
              toast.type === 'error'
                ? 'bg-red-950/90 border-red-500/40 text-red-200'
                : 'bg-emerald-950/90 border-emerald-500/40 text-emerald-200'
            }`}
          >
            <span>{toast.text}</span>
            <button onClick={() => setToast(null)}>
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {tab === 'phones' && (
          <PhoneTable
            phones={phones}
            adbDevices={adbDevices}
            selectedIds={selectedIds}
            setSelectedIds={setSelectedIds}
            search={search}
            setSearch={setSearch}
            folderFilter={folderFilter}
            setFolderFilter={setFolderFilter}
            statusFilter={statusFilter}
            setStatusFilter={setStatusFilter}
            busyId={busyId}
            onOpenCreate={() => setModalState({ mode: 'create' })}
            onOpenEdit={(p) => setModalState({ mode: 'edit', phone: p })}
            onTogglePhone={handleTogglePhone}
            onDeletePhone={handleDeletePhone}
            onOpenControl={(p) => {
              setActivePhone(p);
              setScreenshot('');
              setDeviceInfo(null);
              setIdentityInfo(null);
              refreshControlData(p.id);
            }}
            onOpenScreen={handleOpenScreen}
            onScanAdb={async () => {
              const devs = await invoke('adb_devices');
              setAdbDevices(devs || []);
              notify('success', `Tìm thấy ${(devs || []).length} thiết bị ADB.`);
            }}
            onAttachAdb={handleAttachAdb}
            onBatchAction={handleBatchAction}
            onArrangeGrid={() => handleArrangeWindows(3)}
            onGoApk={() => setTab('apps')}
          />
        )}

        {tab === 'sync' && (
          <SyncPanel
            phones={phones}
            selectedIds={selectedIds}
            setSelectedIds={setSelectedIds}
            windows={windows}
            liveSync={liveSync}
            onSetLiveSync={handleSetLiveSync}
            onRefreshWindows={loadAll}
            onArrange={handleArrangeWindows}
            onSyncAction={handleSyncAction}
          />
        )}

        {tab === 'apps' && (
          <ApkCatalog
            apps={apps}
            selectedPhoneIds={selectedIds}
            busyId={busyId}
            onAddApk={handleAddApkToCatalog}
            onDeleteApk={async (id) => {
              await invoke('phone_app_delete', { id });
              await loadAll();
            }}
            onInstallMany={handleInstallManyApk}
          />
        )}

        {tab === 'profiles' && (
          <div className="space-y-4">
            <div className="flex items-center justify-between">
              <h2 className="text-xl font-semibold">{t.profiles}</h2>
              <button
                onClick={() => setShowNewProfile(!showNewProfile)}
                className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold"
              >
                <Plus className="w-4 h-4" /> Thêm hồ sơ
              </button>
            </div>
            {showNewProfile && (
              <form
                onSubmit={handleAddProfile}
                className="p-4 rounded-xl border border-emerald-500/30 bg-slate-900/80 grid grid-cols-1 md:grid-cols-4 gap-3 text-xs"
              >
                <input
                  type="text"
                  placeholder="Tên hồ sơ"
                  value={newProfile.name}
                  onChange={(e) => setNewProfile({ ...newProfile, name: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <input
                  type="text"
                  placeholder="Thư mục"
                  value={newProfile.folder}
                  onChange={(e) => setNewProfile({ ...newProfile, folder: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <select
                  value={newProfile.proxy}
                  onChange={(e) => setNewProfile({ ...newProfile, proxy: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                >
                  <option value="">Không gắn Proxy</option>
                  {proxies.map((px) => (
                    <option key={px.id} value={`${px.protocol}://${px.host}:${px.port}`}>
                      {px.name}
                    </option>
                  ))}
                </select>
                <button type="submit" className="py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 font-semibold">
                  Tạo hồ sơ
                </button>
              </form>
            )}
            <div className="rounded-xl border border-slate-800 bg-slate-900/40 overflow-hidden">
              <table className="w-full text-left text-xs">
                <thead className="bg-slate-900/80 border-b border-slate-800 text-[11px] uppercase text-slate-400">
                  <tr>
                    <th className="p-3">Tên hồ sơ</th>
                    <th className="p-3">Thư mục</th>
                    <th className="p-3">Proxy</th>
                    <th className="p-3">Trạng thái</th>
                    <th className="p-3 text-right">Thao tác</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-800/60">
                  {profiles.map((pr) => (
                    <tr key={pr.id} className="hover:bg-slate-800/35">
                      <td className="p-3 font-medium text-white">{pr.name}</td>
                      <td className="p-3 text-slate-400">{pr.folder || 'default'}</td>
                      <td className="p-3 font-mono text-cyan-300">{pr.proxy || 'Direct'}</td>
                      <td className="p-3">
                        <span className={pr.state === 'running' ? 'text-emerald-400 font-medium' : 'text-slate-400'}>
                          {pr.state}
                        </span>
                        {pr.window_hidden && (
                          <span className="ml-1.5 text-[10px] px-1.5 py-0.5 rounded bg-slate-800 text-amber-300">
                            Headless
                          </span>
                        )}
                        {cdpMap[pr.id]?.cdp_port && pr.state === 'running' && (
                          <div className="text-[10px] font-mono text-cyan-400 mt-0.5">
                            CDP :{cdpMap[pr.id].cdp_port}
                          </div>
                        )}
                      </td>
                      <td className="p-3 flex justify-end gap-1.5 flex-wrap">
                        <button
                          onClick={async () => {
                            try {
                              if (pr.state === 'running') {
                                await invoke('profile_stop', { id: pr.id });
                              } else {
                                const port = await invoke('profile_start', { id: pr.id });
                                setCdpMap((prev) => ({ ...prev, [pr.id]: { cdp_port: port } }));
                                notify('success', `Đã mở "${pr.name}" với CDP port :${port}`);
                              }
                              await loadAll();
                            } catch (err) {
                              notify('error', String(err));
                            }
                          }}
                          className="px-2.5 py-1 rounded bg-emerald-600/20 text-emerald-300 flex items-center gap-1"
                        >
                          {pr.state === 'running' ? <Square className="w-3 h-3" /> : <Play className="w-3 h-3" />}
                          {pr.state === 'running' ? 'Dừng' : 'Mở'}
                        </button>
                        {pr.state === 'running' && (
                          <button
                            onClick={() => handleFetchCdp(pr.id)}
                            className="px-2.5 py-1 rounded bg-cyan-600/20 text-cyan-300 flex items-center gap-1"
                            title="Lấy & copy WebSocket URL cho Playwright/Puppeteer"
                          >
                            <Cable className="w-3 h-3" /> CDP WS
                          </button>
                        )}
                        <button
                          onClick={async () => {
                            await invoke('profile_toggle_hidden', { id: pr.id, hidden: !pr.window_hidden });
                            await loadAll();
                          }}
                          className="p-1.5 rounded bg-slate-800 text-slate-300 hover:bg-slate-700"
                          title={pr.window_hidden ? 'Tắt chế độ chạy ẩn (Headless)' : 'Bật chế độ chạy ẩn (Headless)'}
                        >
                          {pr.window_hidden ? <EyeOff className="w-3.5 h-3.5 text-amber-300" /> : <Eye className="w-3.5 h-3.5" />}
                        </button>
                        <button
                          onClick={() => handleCopyCookies(pr.id)}
                          className="p-1.5 rounded bg-slate-800 text-slate-300 hover:bg-slate-700"
                          title="Chép Cookie sang hồ sơ khác"
                        >
                          <Cookie className="w-3.5 h-3.5 text-emerald-300" />
                        </button>
                        <button
                          onClick={async () => {
                            const zp = await invoke('profile_backup', { id: pr.id });
                            notify('success', `Đã sao lưu: ${zp}`);
                          }}
                          className="px-2.5 py-1 rounded bg-slate-800 text-slate-200 flex items-center gap-1"
                        >
                          <Archive className="w-3 h-3" /> ZIP
                        </button>
                        <button
                          onClick={async () => {
                            await invoke('profile_delete', { id: pr.id });
                            await loadAll();
                          }}
                          className="p-1.5 rounded bg-red-950/50 text-red-300"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}

        {tab === 'proxies' && (
          <div className="space-y-4">
            <div className="flex items-center justify-between">
              <h2 className="text-xl font-semibold">{t.proxies}</h2>
              <button
                onClick={() => setShowNewProxy(!showNewProxy)}
                className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold"
              >
                <Plus className="w-4 h-4" /> Thêm Proxy
              </button>
            </div>
            {showNewProxy && (
              <form
                onSubmit={handleAddProxy}
                className="p-4 rounded-xl border border-emerald-500/30 bg-slate-900/80 grid grid-cols-1 md:grid-cols-7 gap-2 text-xs"
              >
                <input
                  type="text"
                  placeholder="Tên Proxy"
                  value={newProxy.name}
                  onChange={(e) => setNewProxy({ ...newProxy, name: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <select
                  value={newProxy.protocol}
                  onChange={(e) => setNewProxy({ ...newProxy, protocol: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                >
                  <option value="http">HTTP</option>
                  <option value="socks5">SOCKS5</option>
                </select>
                <input
                  type="text"
                  required
                  placeholder="Host"
                  value={newProxy.host}
                  onChange={(e) => setNewProxy({ ...newProxy, host: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <input
                  type="number"
                  required
                  placeholder="Port"
                  value={newProxy.port}
                  onChange={(e) => setNewProxy({ ...newProxy, port: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <input
                  type="text"
                  placeholder="User"
                  value={newProxy.username}
                  onChange={(e) => setNewProxy({ ...newProxy, username: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <input
                  type="password"
                  placeholder="Pass"
                  value={newProxy.password}
                  onChange={(e) => setNewProxy({ ...newProxy, password: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
                <button type="submit" className="py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 font-semibold">
                  Lưu Proxy
                </button>
              </form>
            )}
            <div className="rounded-xl border border-slate-800 bg-slate-900/40 overflow-hidden">
              <table className="w-full text-left text-xs">
                <thead className="bg-slate-900/80 border-b border-slate-800 text-[11px] uppercase text-slate-400">
                  <tr>
                    <th className="p-3">Tên</th>
                    <th className="p-3">Địa chỉ</th>
                    <th className="p-3">Exit IP / Quốc gia / Múi giờ</th>
                    <th className="p-3 text-right">Thao tác</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-800/60">
                  {proxies.map((px) => {
                    const st = proxyStatus[px.id];
                    return (
                      <tr key={px.id} className="hover:bg-slate-800/35">
                        <td className="p-3 font-medium text-white">{px.name}</td>
                        <td className="p-3 font-mono text-slate-300">
                          {px.protocol}://{px.host}:{px.port}
                        </td>
                        <td className="p-3">
                          {st ? (
                            <span className={st.ok ? 'text-emerald-400' : 'text-red-400'}>{st.detail}</span>
                          ) : px.exit_ip ? (
                            <span className="text-slate-300">
                              {px.exit_ip} {px.country ? `• ${px.country} (${px.timezone})` : ''}
                            </span>
                          ) : (
                            <span className="text-slate-500">Chưa kiểm tra</span>
                          )}
                        </td>
                        <td className="p-3 flex justify-end gap-1.5">
                          <button
                            onClick={() => handleCheckProxy(px)}
                            disabled={busyId === px.id}
                            className="px-2.5 py-1 rounded bg-slate-800 hover:bg-slate-700"
                          >
                            {busyId === px.id ? '...' : 'Kiểm tra'}
                          </button>
                          <button
                            onClick={async () => {
                              await invoke('proxy_delete', { id: px.id });
                              await loadAll();
                            }}
                            className="p-1.5 rounded bg-red-950/50 text-red-300"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </div>
        )}

        {tab === 'vm' && vmStatus && (
          <div className="max-w-3xl space-y-4">
            <div className="flex items-center justify-between">
              <h2 className="text-xl font-semibold">Môi trường Ảo hóa QEMU + ARM (WHPX)</h2>
              <button
                onClick={async () => {
                  const sel = await openDialog({
                    multiple: false,
                    filters: [{ name: 'Android ISO (BlissOS / Android-x86)', extensions: ['iso'] }],
                  });
                  if (!sel || typeof sel !== 'string') return;
                  try {
                    const dst = await invoke('vm_import_iso', { isoPath: sel });
                    notify('success', `Đã nạp file ISO vào: ${dst}`);
                    await loadAll();
                  } catch (err) {
                    notify('error', String(err));
                  }
                }}
                className="flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold text-white"
              >
                <Plus className="w-3.5 h-3.5" /> Nạp file ISO Android-x86 / BlissOS
              </button>
            </div>
            <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-3 text-xs">
              <div className="text-slate-300">
                Thư mục gói VM ưu tiên (ổ lưu trữ chính):{' '}
                <code className="text-emerald-400">{vmStatus.vm_pack_dir}</code>
              </div>
              <div className="grid grid-cols-2 gap-2.5 pt-2">
                {[
                  ['QEMU (qemu-system-x86_64.exe)', vmStatus.qemu_ready],
                  ['sing-box Proxy Engine', vmStatus.singbox_ready],
                  ['scrcpy Display Engine', vmStatus.scrcpy_ready],
                  ['Magisk resetprop (Spoof + ARM)', vmStatus.resetprop_ready],
                  ['LUKS AES-256-XTS Encrypted Overlay', vmStatus.luks_overlay_ready],
                  ['QEMU-Redroid Bootable (Kernel+Initrd+RootFS / ISO)', vmStatus.qemu_redroid_bootable],
                  ['Bộ source build Kernel/Mask (runtime/kernel — Linux/WSL2)', vmStatus.kernel_kit_source_present],
                  ['Android ISO (BlissOS / Android-x86)', vmStatus.iso_ready],
                  ['Redroid Kernel + Initrd + RootFS', vmStatus.kernel_ready && vmStatus.initrd_ready && vmStatus.rootfs_ready],
                ].map(([label, ok]) => (
                  <div key={label} className="flex items-center justify-between p-3 rounded-lg bg-slate-950 border border-slate-800">
                    <span>{label}</span>
                    <span className={ok ? 'text-emerald-400 font-semibold' : 'text-amber-400'}>
                      {ok ? '✅ Sẵn sàng' : '⏳ Chưa có'}
                    </span>
                  </div>
                ))}
              </div>

              {/* LUKS AES-256-XTS Encrypted Overlay Panel */}
              <div className="p-4 rounded-xl border border-emerald-500/25 bg-slate-950/80 space-y-2.5">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex items-center gap-2 font-semibold text-white">
                    <Lock className="w-4 h-4 text-emerald-400" />
                    Ổ đĩa mã hóa LUKS Overlay (AES-256-XTS + Windows Named Pipe)
                  </div>
                  <div className="flex items-center gap-2">
                    {luksInfo?.exists && (
                      <button
                        onClick={handleVerifyLuksPipe}
                        disabled={busyId === 'luks-verify'}
                        className="px-3 py-1.5 rounded-lg bg-cyan-600/25 hover:bg-cyan-600/40 text-cyan-200 font-medium"
                      >
                        {busyId === 'luks-verify' ? 'Đang thử...' : 'Test mở khóa Named Pipe'}
                      </button>
                    )}
                    <button
                      onClick={handleCreateLuksOverlay}
                      disabled={busyId === 'luks-create' || !vmStatus.qemu_ready}
                      className="px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white font-semibold"
                    >
                      {busyId === 'luks-create'
                        ? 'Đang mã hóa...'
                        : luksInfo?.exists
                        ? 'Tạo lại LUKS Overlay (64 MB)'
                        : 'Khởi tạo LUKS Overlay (64 MB)'}
                    </button>
                  </div>
                </div>
                {luksInfo?.exists ? (
                  <div className="grid grid-cols-2 gap-1.5 font-mono text-[11px] text-slate-400">
                    <div>File: <span className="text-emerald-300">{luksInfo.path}</span></div>
                    <div>Thuật toán: <span className="text-cyan-300">{luksInfo.cipher} / {luksInfo.hash}</span></div>
                    <div>Dung lượng: <span className="text-slate-200">{luksInfo.virtual_size || '64 MiB'}</span></div>
                    <div>Lưu khóa: <span className="text-slate-200">{luksInfo.key_storage}</span></div>
                  </div>
                ) : (
                  <div className="text-slate-400">
                    Chưa khởi tạo file <code>overlay-ah-mask.img</code>. Bấm nút bên trên để tạo ổ mã hóa LUKS chuẩn AES-256-XTS độc lập, lưu khóa tự động trong Windows Credential Manager và truyền trong RAM qua Named Pipe khi chạy QEMU.
                  </div>
                )}
              </div>

              <div className="text-slate-400 pt-2 border-t border-slate-800">
                💡 Động cơ <b>QEMU-AVD WHPX</b> (chạy Android 15 + <code>-icc-profile</code> SIM gốc + <code>libndk_translation</code> + <code>scrcpy</code> + <code>resetprop</code>) đang hoạt động thực tế. Để boot <b>QEMU-Redroid thuần</b>, cần chạy <code>runtime/kernel/build_vm_pack.sh</code> trên máy Linux/WSL2 (để sinh đủ <code>bzImage</code>, <code>initrd.img</code>, <code>rootfs.img</code>, <code>data-template.img</code>) hoặc nạp file ISO Android-x86/BlissOS.
              </div>
            </div>
          </div>
        )}

        {tab === 'logs' && (
          <div className="space-y-4">
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-xl font-semibold">{t.logs}</h2>
                <p className="text-xs text-slate-400">
                  Nhật ký kiểm toán thật lưu trong SQLite (<code>androidhub.sqlite3 • logs</code>)
                </p>
              </div>
              <div className="flex gap-2">
                <button
                  onClick={loadAll}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
                >
                  <RefreshCw className="w-3.5 h-3.5" /> Làm mới
                </button>
                <button
                  onClick={async () => {
                    await invoke('logs_clear');
                    notify('success', 'Đã xóa nhật ký.');
                    await loadAll();
                  }}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-red-950/60 hover:bg-red-900/60 text-red-300 text-xs"
                >
                  <Trash2 className="w-3.5 h-3.5" /> Xóa log
                </button>
              </div>
            </div>
            <div className="rounded-xl border border-slate-800 bg-slate-900/40 overflow-hidden">
              <table className="w-full text-left text-xs">
                <thead className="bg-slate-900/80 border-b border-slate-800 text-[11px] uppercase text-slate-400">
                  <tr>
                    <th className="p-3 w-44">Thời gian</th>
                    <th className="p-3 w-20">Mức</th>
                    <th className="p-3 w-24">Nguồn</th>
                    <th className="p-3">Nội dung</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-800/60 font-mono text-[11px]">
                  {logs.length === 0 ? (
                    <tr>
                      <td colSpan={4} className="p-8 text-center text-slate-500">
                        Chưa có bản ghi nhật ký nào.
                      </td>
                    </tr>
                  ) : (
                    logs.map((row) => (
                      <tr key={row.id} className="hover:bg-slate-800/35">
                        <td className="p-2.5 text-slate-400">{row.created_at.replace('T', ' ').slice(0, 19)}</td>
                        <td className="p-2.5">
                          <span
                            className={`px-1.5 py-0.5 rounded font-semibold ${
                              row.level === 'ERROR'
                                ? 'bg-red-500/20 text-red-300'
                                : row.level === 'WARN'
                                ? 'bg-amber-500/20 text-amber-300'
                                : 'bg-emerald-500/15 text-emerald-300'
                            }`}
                          >
                            {row.level}
                          </span>
                        </td>
                        <td className="p-2.5 text-cyan-300">{row.source}</td>
                        <td className="p-2.5 text-slate-200">{row.message}</td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
          </div>
        )}

        {tab === 'api' && (
          <div className="max-w-2xl space-y-4">
            <h2 className="text-xl font-semibold">{t.api}</h2>
            <div className="p-4 rounded-xl border border-amber-500/30 bg-amber-500/10 text-xs text-amber-200">
              {t.tokenWarn}
            </div>
            <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-4 text-xs">
              <div>
                <div className="text-slate-400 mb-1">Local API Endpoint</div>
                <code className="block p-2.5 rounded-lg bg-slate-950 text-cyan-400">
                  http://127.0.0.1:{apiInfo.port}
                </code>
              </div>
              <div>
                <div className="text-slate-400 mb-1">Bearer / x-api-key</div>
                <div className="flex items-center gap-2">
                  <code className="flex-1 p-2.5 rounded-lg bg-slate-950 text-emerald-400 overflow-x-auto">
                    {apiInfo.token}
                  </code>
                  <button
                    onClick={() => copyText('token', apiInfo.token)}
                    className="flex items-center gap-1.5 px-3 py-2.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                  >
                    {copiedKey === 'token' ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
                    {copiedKey === 'token' ? t.copied : 'Copy'}
                  </button>
                  <button
                    onClick={async () => {
                      await invoke('regenerate_token');
                      await loadAll();
                    }}
                    className="flex items-center gap-1.5 px-3 py-2.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                  >
                    <RefreshCw className="w-3.5 h-3.5" /> {t.regenToken}
                  </button>
                </div>
              </div>
              <div>
                <div className="text-slate-400 mb-1">MCP Config</div>
                <pre className="p-3 rounded-lg bg-slate-950 text-slate-300 overflow-x-auto">
                  {JSON.stringify(apiInfo.mcpConfig, null, 2)}
                </pre>
                <button
                  onClick={() => copyText('mcp', JSON.stringify(apiInfo.mcpConfig, null, 2))}
                  className="mt-2 flex items-center gap-2 px-3.5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 font-medium"
                >
                  {copiedKey === 'mcp' ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                  {copiedKey === 'mcp' ? t.copied : t.copyMcp}
                </button>
              </div>
              {apiInfo.dataRoot && (
                <div className="pt-2 border-t border-slate-800 text-slate-400">
                  DB riêng: <span className="font-mono text-slate-300">{apiInfo.dataRoot}\androidhub.sqlite3</span>
                </div>
              )}
            </div>

            <form
              onSubmit={handleSaveAiConfig}
              className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-3 text-xs"
            >
              <div className="flex items-center justify-between">
                <div className="font-semibold text-white">Cấu hình AI Provider thật (cho POST /v1/messages)</div>
                <span className={aiCfg.configured ? 'text-emerald-400' : 'text-amber-400'}>
                  {aiCfg.configured ? '✅ Đã cấu hình' : '⏳ Chưa cấu hình (trả 503)'}
                </span>
              </div>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-2">
                <input
                  type="text"
                  placeholder="http://127.0.0.1:11434/v1/chat/completions"
                  value={aiCfg.base_url}
                  onChange={(e) => setAiCfg({ ...aiCfg, base_url: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono"
                />
                <input
                  type="text"
                  placeholder="Model (VD: llama3.2)"
                  value={aiCfg.model}
                  onChange={(e) => setAiCfg({ ...aiCfg, model: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono"
                />
                <input
                  type="password"
                  placeholder={aiCfg.has_api_key ? '•••••••• (đã lưu Credential Manager)' : 'API Key (tùy chọn)'}
                  value={aiCfg.api_key}
                  onChange={(e) => setAiCfg({ ...aiCfg, api_key: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                />
              </div>
              <button
                type="submit"
                className="px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-semibold"
              >
                Lưu AI Provider
              </button>
            </form>
          </div>
        )}

        {tab === 'docs' && (
          <div className="max-w-3xl space-y-4">
            <h2 className="text-xl font-semibold">{t.docs}</h2>
            <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-2.5 text-xs">
              {[
                ['POST', '/mcp', 'MCP Streamable HTTP JSON-RPC 2.0 (28 công cụ gồm human_tap/swipe/pinch, resources/prompts)'],
                ['GET', '/mcp', 'MCP SSE stream endpoint (200 text/event-stream)'],
                ['POST', '/v1/phones/{id}/touch/human-tap', 'Chạm người thật tầng nhân evdev MT (áp lực + diện tích ngón tay + rung ±3px)'],
                ['POST', '/v1/phones/{id}/touch/human-swipe', 'Vuốt cong Bezier + gia tốc S-curve tầng nhân evdev MT'],
                ['POST', '/v1/phones/{id}/touch/long-press', 'Nhấn giữ tự nhiên có độ rung ngón tay'],
                ['POST', '/v1/phones/{id}/touch/pinch', 'Zoom 2 ngón thật (ABS_MT_SLOT 0 & 1 đồng thời)'],
                ['GET', '/v1/phones/{id}/touch/caps', 'Kiểm tra thiết bị cảm ứng /dev/input/eventN'],
                ['GET', '/v1/status', 'Trạng thái tổng quan (port, MCP, AI, LUKS, QEMU bootable)'],
                ['GET', '/v1/logs', 'Đọc nhật ký kiểm toán SQLite (?limit=100)'],
                ['POST', '/v1/ai/config', 'Cấu hình AI Provider thật (Ollama/LM Studio/OpenAI-compatible)'],
                ['POST', '/v1/messages', 'Chuyển tiếp thật tới AI Provider (trả 503 nếu chưa cấu hình)'],
                ['GET', '/v1/sim-carriers', 'Danh sách 12 quốc gia & nhà mạng SIM (MCC/MNC)'],
                ['GET', '/v1/adb/devices', 'Danh sách thiết bị ADB đang kết nối'],
                ['GET', '/v1/phones', 'Danh sách điện thoại'],
                ['POST', '/v1/phones/{id}/start', 'Khởi chạy điện thoại (không lock DB, có cancel token)'],
                ['POST', '/v1/phones/{id}/stop', 'Dừng điện thoại & hủy provisioner ngay lập tức'],
                ['POST', '/v1/phones/{id}/proxy', 'Gán Proxy & khởi động lại sing-box nóng'],
                ['POST', '/v1/phones/{id}/new-identity', 'Sinh danh tính IMEI/IMSI/ICCID/MAC mới'],
                ['POST', '/v1/phones/{id}/apply-identity', 'Áp dụng nóng Android 15 + SIM (kiểm tra thật adb root)'],
                ['POST', '/v1/phones/{id}/region/follow-network', 'Khớp vùng/múi giờ/GPS theo Proxy (12 quốc gia)'],
                ['POST', '/v1/phones/{id}/proxy-rotation/select', 'Xoay sang Proxy kế tiếp & tự khởi động lại sing-box'],
                ['POST', '/v1/phones/{id}/adb/open-app', 'Mở ứng dụng theo package {"package":"..."}'],
                ['POST', '/v1/phones/{id}/adb/force-stop', 'Buộc dừng ứng dụng {"package":"..."}'],
                ['POST', '/v1/phones/{id}/adb/clear-data', 'Xóa dữ liệu ứng dụng {"package":"..."}'],
                ['GET', '/v1/profiles/{id}/automation', 'Lấy CDP ws_endpoint & page_ws_endpoint cho Playwright'],
                ['POST', '/v1/profiles/{id}/browser/navigate', 'Điều hướng URL qua CDP WebSocket thật'],
                ['POST', '/v1/profiles/{id}/browser/evaluate', 'Chạy JavaScript qua CDP WebSocket thật'],
                ['GET', '/v1/profiles/{id}/cookies', 'Đọc Cookie sống qua CDP Storage.getCookies'],
                ['POST', '/v1/profiles/{id}/copy-cookies', 'Chép Cookie sống qua CDP hoặc file offline'],
                ['POST', '/v1/proxies/check', 'Kiểm tra Proxy HTTP/SOCKS5 (RFC 1928/1929 user/pass auth)'],
                ['POST', '/v1/vm/luks/create', 'Khởi tạo ổ đĩa mã hóa LUKS AES-256-XTS'],
                ['POST', '/v1/vm/luks/verify-pipe', 'Kiểm chứng QEMU giải mã LUKS qua Windows Named Pipe'],
              ].map(([m, p, d]) => (
                <div key={p} className="flex items-center gap-3 py-1.5 border-b border-slate-800/70 last:border-0">
                  <span className={`w-12 text-center py-0.5 rounded font-mono font-bold ${m === 'GET' ? 'bg-cyan-500/15 text-cyan-400' : 'bg-emerald-500/15 text-emerald-400'}`}>
                    {m}
                  </span>
                  <code className="text-slate-200 font-mono min-w-[230px]">{p}</code>
                  <span className="text-slate-400">{d}</span>
                </div>
              ))}
            </div>
          </div>
        )}
      </main>

      {/* Compact Phone Create / Edit Modal */}
      {modalState && (
        <PhoneModal
          mode={modalState.mode}
          initialPhone={modalState.phone}
          phoneCount={phones.length}
          busy={busyId === 'create-phone'}
          presets={presets}
          proxies={proxies}
          apps={apps}
          vmStatus={vmStatus}
          onClose={() => setModalState(null)}
          onSaveCreate={handleSaveCreatePhone}
          onSaveEdit={handleSaveEditPhone}
          onNewIdentity={handleNewIdentity}
          onApplyIdentityLive={handleApplyIdentityLive}
          onRotateProxy={handleRotateProxy}
          onApplyGps={handleApplyGps}
          onFollowNetwork={handleFollowNetwork}
          onInstallApkFromCatalog={handleInstallManyApk}
        />
      )}

      {/* Remote Control Drawer */}
      <RemoteDrawer
        activePhone={activePhone}
        screenshot={screenshot}
        deviceInfo={deviceInfo}
        identityInfo={identityInfo}
        inputText={inputText}
        setInputText={setInputText}
        inputUrl={inputUrl}
        setInputUrl={setInputUrl}
        busyId={busyId}
        humanMode={humanMode}
        setHumanMode={setHumanMode}
        onClose={() => setActivePhone(null)}
        onRefresh={refreshControlData}
        onTapPixel={handleTapPixel}
        onSwipePixels={handleSwipePixels}
        onLongPressPixel={handleLongPressPixel}
        onPinchPixels={handlePinchPixels}
        onSendKey={handleSendKey}
        onSendText={handleSendText}
        onOpenUrl={handleOpenUrl}
        onInstallApk={handleInstallSingleApk}
        onNewIdentity={() => activePhone && handleNewIdentity(activePhone.id)}
      />
    </div>
  );
}
