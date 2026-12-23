import { useEffect, useRef, useState } from 'react';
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
  Sliders,
  Camera,
  FolderOpen,
  Archive,
  Send,
  Link as LinkIcon,
  Download,
  Fingerprint,
  Wifi,
  X,
  Home,
  ArrowLeft,
  Layers,
} from 'lucide-react';

const I18N = {
  vi: {
    phones: 'Điện thoại Android',
    profiles: 'Hồ sơ Trình duyệt',
    proxies: 'Quản lý Proxy',
    api: 'Local API & MCP',
    docs: 'Tài liệu API',
    addPhone: 'Thêm điện thoại',
    addProfile: 'Thêm hồ sơ',
    addProxy: 'Thêm Proxy',
    start: 'Khởi chạy',
    stop: 'Dừng',
    running: 'Đang chạy',
    stopped: 'Đã dừng',
    delete: 'Xóa',
    control: 'Điều khiển',
    scanAdb: 'Quét thiết bị ADB',
    tokenWarn:
      'Lưu ý: File cấu hình lưu API key dạng văn bản thuần; không chia sẻ. claude.ai và Claude Desktop không gọi được 127.0.0.1.',
    regenToken: 'Tạo lại Token',
    copyMcp: 'Sao chép MCP Config',
    copied: 'Đã chép!',
    openFolder: 'Mở thư mục dữ liệu',
    totalPhones: 'Tổng số máy',
    runningPhones: 'Đang chạy',
    adbOnline: 'Thiết bị ADB Online',
    backup: 'Sao lưu ZIP',
    check: 'Kiểm tra',
    emptyPhones: 'Chưa có máy nào. Bấm "Thêm điện thoại" hoặc quét thiết bị ADB đang cắm.',
  },
  en: {
    phones: 'Android Phones',
    profiles: 'Browser Profiles',
    proxies: 'Proxies',
    api: 'Local API & MCP',
    docs: 'API Docs',
    addPhone: 'Add Phone',
    addProfile: 'Add Profile',
    addProxy: 'Add Proxy',
    start: 'Start',
    stop: 'Stop',
    running: 'Running',
    stopped: 'Stopped',
    delete: 'Delete',
    control: 'Control',
    scanAdb: 'Scan ADB Devices',
    tokenWarn:
      'Copy includes the real API key. Configuration files store the key in plain text; do not share. claude.ai and Claude Desktop cannot call 127.0.0.1.',
    regenToken: 'Regenerate Token',
    copyMcp: 'Copy MCP Config',
    copied: 'Copied!',
    openFolder: 'Open Data Folder',
    totalPhones: 'Total Phones',
    runningPhones: 'Running',
    adbOnline: 'ADB Online',
    backup: 'Backup ZIP',
    check: 'Check',
    emptyPhones: 'No phones yet. Click "Add Phone" or scan connected ADB devices.',
  },
};

export default function App() {
  const [lang, setLang] = useState('vi');
  const [tab, setTab] = useState('phones');
  const [phones, setPhones] = useState([]);
  const [presets, setPresets] = useState([]);
  const [profiles, setProfiles] = useState([]);
  const [proxies, setProxies] = useState([]);
  const [adbDevices, setAdbDevices] = useState([]);
  const [apiInfo, setApiInfo] = useState({ port: 51790, token: '', dataRoot: '', mcpConfig: {} });
  const [toast, setToast] = useState(null);
  const [copiedKey, setCopiedKey] = useState('');
  const [busyId, setBusyId] = useState('');

  // Phone creation form
  const [showNewPhone, setShowNewPhone] = useState(false);
  const [newPhone, setNewPhone] = useState({
    name: '',
    preset: 'poco-f6',
    country: 'JP',
    runtime: 'avd',
    adb_serial: '',
    proxy: '',
    autoStart: true,
  });

  // Profile creation form
  const [showNewProfile, setShowNewProfile] = useState(false);
  const [newProfile, setNewProfile] = useState({ name: '', folder: 'default', proxy: '' });

  // Proxy creation form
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

  // Remote Control Drawer
  const [activePhone, setActivePhone] = useState(null);
  const [screenshot, setScreenshot] = useState('');
  const [deviceInfo, setDeviceInfo] = useState(null);
  const [inputText, setInputText] = useState('');
  const [inputUrl, setInputUrl] = useState('https://google.com');
  const [identityInfo, setIdentityInfo] = useState(null);
  const imgRef = useRef(null);

  const t = I18N[lang];

  const notify = (type, text) => {
    setToast({ type, text });
  };

  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), 4500);
    return () => clearTimeout(timer);
  }, [toast]);

  const loadAll = async () => {
    try {
      const [ph, ps, pr, px, ap, devs] = await Promise.all([
        invoke('phones_list'),
        invoke('phone_presets'),
        invoke('profiles_list'),
        invoke('proxies_list'),
        invoke('api_settings'),
        invoke('adb_devices').catch(() => []),
      ]);
      setPhones(ph);
      setPresets(ps);
      setProfiles(pr);
      setProxies(px);
      setApiInfo(ap);
      setAdbDevices(devs || []);
    } catch (err) {
      notify('error', String(err));
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  const handleScanAdb = async () => {
    try {
      const devs = await invoke('adb_devices');
      setAdbDevices(devs || []);
      notify('success', `Tìm thấy ${(devs || []).length} thiết bị ADB đang kết nối.`);
    } catch (err) {
      notify('error', `Lỗi quét ADB: ${err}`);
    }
  };

  const handleAttachAdbDevice = async (dev) => {
    try {
      await invoke('phone_create', {
        name: dev.model || dev.serial,
        preset: 'poco-f6',
        runtime: 'adb',
        adbSerial: dev.serial,
        country: 'VN',
        proxy: '',
      });
      notify('success', `Đã gắn thiết bị ${dev.serial} vào Android Hub.`);
      await loadAll();
    } catch (err) {
      notify('error', `Không gắn được thiết bị: ${err}`);
    }
  };

  const handleAddPhone = async (e) => {
    e.preventDefault();
    setBusyId('create-phone');
    try {
      const created = await invoke('phone_create', {
        name: newPhone.name.trim() || `POCO-F6-${phones.length + 1}`,
        preset: newPhone.preset,
        runtime: newPhone.runtime,
        adbSerial: newPhone.runtime === 'adb' ? newPhone.adb_serial.trim() : '',
        country: newPhone.country,
        proxy: newPhone.proxy,
      });
      setShowNewPhone(false);
      setNewPhone({
        name: '',
        preset: 'poco-f6',
        country: 'JP',
        runtime: 'avd',
        adb_serial: '',
        proxy: '',
        autoStart: true,
      });
      if (newPhone.autoStart) {
        await invoke('phone_start', { id: created.id });
        notify('success', `Đã tạo và khởi chạy máy "${created.name}" (${created.adb_serial}).`);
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

  const handleTogglePhone = async (p) => {
    setBusyId(p.id);
    try {
      const action = p.state === 'running' ? 'phone_stop' : 'phone_start';
      await invoke(action, { id: p.id });
      notify('success', p.state === 'running' ? `Đã dừng "${p.name}".` : `Đang khởi chạy "${p.name}"...`);
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi bật/tắt máy: ${err}`);
    } finally {
      setBusyId('');
    }
  };

  const handleDeletePhone = async (p) => {
    setBusyId(p.id);
    try {
      await invoke('phone_delete', { id: p.id });
      if (activePhone?.id === p.id) setActivePhone(null);
      notify('success', `Đã xóa "${p.name}" và dọn sạch AVD liên quan.`);
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi xóa máy: ${err}`);
    } finally {
      setBusyId('');
    }
  };

  const openControlDrawer = async (p) => {
    setActivePhone(p);
    setScreenshot('');
    setDeviceInfo(null);
    setIdentityInfo(null);
    await refreshControlData(p.id);
  };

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

  const handleScreenTap = async (e) => {
    if (!activePhone || !imgRef.current) return;
    const rect = imgRef.current.getBoundingClientRect();
    const natW = imgRef.current.naturalWidth || 1080;
    const natH = imgRef.current.naturalHeight || 2400;
    const x = Math.round(((e.clientX - rect.left) / rect.width) * natW);
    const y = Math.round(((e.clientY - rect.top) / rect.height) * natH);
    try {
      await invoke('adb_tap', { id: activePhone.id, x, y });
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', `Lỗi chạm (${x},${y}): ${err}`);
    }
  };

  const handleSendKey = async (key) => {
    if (!activePhone) return;
    try {
      await invoke('adb_key', { id: activePhone.id, key });
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', `Lỗi gửi phím ${key}: ${err}`);
    }
  };

  const handleSendText = async (e) => {
    e.preventDefault();
    if (!activePhone || !inputText.trim()) return;
    try {
      await invoke('adb_text', { id: activePhone.id, text: inputText });
      setInputText('');
      setTimeout(() => refreshControlData(activePhone.id), 450);
    } catch (err) {
      notify('error', `Lỗi gõ chữ: ${err}`);
    }
  };

  const handleOpenUrl = async (e) => {
    e.preventDefault();
    if (!activePhone || !inputUrl.trim()) return;
    try {
      await invoke('adb_open_url', { id: activePhone.id, url: inputUrl.trim() });
      notify('success', 'Đã gửi lệnh mở URL.');
      setTimeout(() => refreshControlData(activePhone.id), 900);
    } catch (err) {
      notify('error', `Lỗi mở URL: ${err}`);
    }
  };

  const handleInstallApk = async () => {
    if (!activePhone) return;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: 'Android APK', extensions: ['apk'] }],
      });
      if (!selected || typeof selected !== 'string') return;
      setBusyId('apk');
      const res = await invoke('adb_install_apk', { id: activePhone.id, apkPath: selected });
      notify('success', `Cài APK thành công: ${res || 'OK'}`);
    } catch (err) {
      notify('error', `Lỗi cài APK: ${err}`);
    } finally {
      setBusyId('');
    }
  };

  const handleNewIdentity = async () => {
    if (!activePhone) return;
    try {
      const res = await invoke('phone_new_identity', { id: activePhone.id });
      setIdentityInfo(res);
      notify('success', `Đã sinh danh tính mới (IMEI: ${res.imei}).`);
    } catch (err) {
      notify('error', `Lỗi đổi danh tính: ${err}`);
    }
  };

  // Browser Profiles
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
      notify('success', 'Đã tạo hồ sơ trình duyệt mới.');
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi tạo hồ sơ: ${err}`);
    }
  };

  const handleToggleProfile = async (pr) => {
    try {
      await invoke(pr.state === 'running' ? 'profile_stop' : 'profile_start', { id: pr.id });
      notify('success', pr.state === 'running' ? `Đã đóng "${pr.name}".` : `Đã mở trình duyệt "${pr.name}".`);
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi mở/đóng trình duyệt: ${err}`);
    }
  };

  const handleBackupProfile = async (pr) => {
    try {
      const zipPath = await invoke('profile_backup', { id: pr.id });
      notify('success', `Đã sao lưu ZIP: ${zipPath}`);
    } catch (err) {
      notify('error', `Lỗi sao lưu: ${err}`);
    }
  };

  const handleDeleteProfile = async (pr) => {
    try {
      await invoke('profile_delete', { id: pr.id });
      notify('success', `Đã xóa hồ sơ "${pr.name}".`);
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi xóa hồ sơ: ${err}`);
    }
  };

  // Proxies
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
      notify('success', 'Đã thêm Proxy mới (mật khẩu lưu an toàn).');
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi thêm Proxy: ${err}`);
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

  const handleDeleteProxy = async (px) => {
    try {
      await invoke('proxy_delete', { id: px.id });
      notify('success', `Đã xóa Proxy "${px.name}".`);
      await loadAll();
    } catch (err) {
      notify('error', `Lỗi xóa Proxy: ${err}`);
    }
  };

  const copyText = (key, text) => {
    navigator.clipboard?.writeText(text);
    setCopiedKey(key);
    setTimeout(() => setCopiedKey(''), 2000);
  };

  const handleRegenToken = async () => {
    try {
      await invoke('regenerate_token');
      notify('success', 'Đã tạo lại API Token mới.');
      await loadAll();
    } catch (err) {
      notify('error', String(err));
    }
  };

  const handleOpenDataFolder = async () => {
    try {
      await invoke('open_data_folder');
    } catch (err) {
      notify('error', String(err));
    }
  };

  const navItems = [
    { id: 'phones', label: t.phones, icon: Smartphone, count: phones.length },
    { id: 'profiles', label: t.profiles, icon: Globe, count: profiles.length },
    { id: 'proxies', label: t.proxies, icon: Shield, count: proxies.length },
    { id: 'api', label: t.api, icon: Terminal },
    { id: 'docs', label: t.docs, icon: BookOpen },
  ];

  const runningCount = phones.filter((p) => p.state === 'running').length;
  const onlineAdbCount = adbDevices.filter((d) => d.state === 'device').length;

  return (
    <div className="flex h-screen bg-slate-950 text-slate-100 overflow-hidden">
      {/* Sidebar */}
      <aside className="w-64 shrink-0 border-r border-slate-800/80 bg-slate-900/70 p-4 flex flex-col justify-between">
        <div>
          <div className="flex items-center justify-between mb-6 px-2">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-lg bg-emerald-500/20 border border-emerald-500/40 flex items-center justify-center text-emerald-400">
                <Smartphone className="w-4 h-4" />
              </div>
              <div>
                <h1 className="text-base font-bold tracking-tight text-white">Android Hub</h1>
                <p className="text-[11px] text-slate-400">v0.4.11 • Local-First</p>
              </div>
            </div>
            <button
              onClick={() => setLang(lang === 'vi' ? 'en' : 'vi')}
              className="px-2 py-1 text-[11px] font-semibold rounded bg-slate-800 hover:bg-slate-700 text-slate-200 uppercase transition"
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
                  className={`w-full flex items-center justify-between px-3 py-2.5 rounded-lg text-sm font-medium transition ${
                    active
                      ? 'bg-emerald-500/15 text-emerald-400 border border-emerald-500/30'
                      : 'text-slate-300 hover:bg-slate-800/70 border border-transparent'
                  }`}
                >
                  <span className="flex items-center gap-3">
                    <Icon className="w-4 h-4" />
                    {item.label}
                  </span>
                  {typeof item.count === 'number' && (
                    <span className="text-[11px] px-1.5 py-0.5 rounded bg-slate-800 text-slate-400">
                      {item.count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        <div className="space-y-2 pt-4 border-t border-slate-800/80">
          <div className="flex items-center gap-2 px-2 text-xs text-slate-400">
            <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
            API: 127.0.0.1:{apiInfo.port}
          </div>
          <button
            onClick={handleOpenDataFolder}
            className="w-full flex items-center justify-center gap-2 px-3 py-1.5 rounded-lg bg-slate-800/80 hover:bg-slate-800 text-xs text-slate-300 transition"
          >
            <FolderOpen className="w-3.5 h-3.5" /> {t.openFolder}
          </button>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-auto p-6 relative">
        {toast && (
          <div
            className={`fixed top-4 right-4 z-50 flex items-center gap-3 px-4 py-3 rounded-xl border text-xs shadow-xl backdrop-blur ${
              toast.type === 'error'
                ? 'bg-red-950/90 border-red-500/40 text-red-200'
                : 'bg-emerald-950/90 border-emerald-500/40 text-emerald-200'
            }`}
          >
            <span>{toast.text}</span>
            <button onClick={() => setToast(null)} className="opacity-70 hover:opacity-100">
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* TAB: PHONES */}
        {tab === 'phones' && (
          <div className="space-y-6">
            {/* Stats */}
            <div className="grid grid-cols-3 gap-4">
              <div className="p-4 rounded-xl border border-slate-800/80 bg-slate-900/50">
                <div className="text-xs text-slate-400">{t.totalPhones}</div>
                <div className="text-2xl font-bold text-white mt-1">{phones.length}</div>
              </div>
              <div className="p-4 rounded-xl border border-slate-800/80 bg-slate-900/50">
                <div className="text-xs text-slate-400">{t.runningPhones}</div>
                <div className="text-2xl font-bold text-emerald-400 mt-1">{runningCount}</div>
              </div>
              <div className="p-4 rounded-xl border border-slate-800/80 bg-slate-900/50">
                <div className="text-xs text-slate-400">{t.adbOnline}</div>
                <div className="text-2xl font-bold text-cyan-400 mt-1">{onlineAdbCount}</div>
              </div>
            </div>

            {/* Header Actions */}
            <div className="flex flex-wrap items-center justify-between gap-3">
              <h2 className="text-xl font-semibold text-white">{t.phones}</h2>
              <div className="flex items-center gap-2">
                <button
                  onClick={handleScanAdb}
                  className="flex items-center gap-2 px-3.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium transition"
                >
                  <Wifi className="w-3.5 h-3.5 text-cyan-400" /> {t.scanAdb}
                </button>
                <button
                  onClick={() => setShowNewPhone(!showNewPhone)}
                  className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-sm font-medium transition"
                >
                  <Plus className="w-4 h-4" /> {t.addPhone}
                </button>
              </div>
            </div>

            {/* New Phone Form */}
            {showNewPhone && (
              <form
                onSubmit={handleAddPhone}
                className="p-4 rounded-xl border border-emerald-500/30 bg-slate-900/80 space-y-3"
              >
                <div className="grid grid-cols-1 md:grid-cols-3 lg:grid-cols-5 gap-3">
                  <input
                    type="text"
                    placeholder="Tên máy (VD: POCO F6 - 01)"
                    value={newPhone.name}
                    onChange={(e) => setNewPhone({ ...newPhone, name: e.target.value })}
                    className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm focus:border-emerald-500 outline-none"
                  />
                  <select
                    value={newPhone.preset}
                    onChange={(e) => setNewPhone({ ...newPhone, preset: e.target.value })}
                    className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                  >
                    {(presets.length > 0
                      ? presets
                      : [
                          { id: 'poco-f6', label: 'POCO F6 (24069PC21G)' },
                          { id: 'lab-c', label: 'Galaxy A52 5G (SM-A526B)' },
                          { id: 'lab-d', label: 'Galaxy S23 Ultra (SM-S918B)' },
                        ]
                    ).map((ps) => (
                      <option key={ps.id} value={ps.id}>
                        {ps.label}
                      </option>
                    ))}
                  </select>
                  <select
                    value={newPhone.country}
                    onChange={(e) => setNewPhone({ ...newPhone, country: e.target.value })}
                    className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                  >
                    <option value="JP">JP — NTT DOCOMO</option>
                    <option value="US">US — T-Mobile</option>
                    <option value="VN">VN — Viettel</option>
                  </select>
                  <select
                    value={newPhone.runtime}
                    onChange={(e) => setNewPhone({ ...newPhone, runtime: e.target.value })}
                    className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                  >
                    <option value="avd">Máy ảo AVD độc lập</option>
                    <option value="adb">Máy thật / ADB có sẵn</option>
                  </select>
                  <select
                    value={newPhone.proxy}
                    onChange={(e) => setNewPhone({ ...newPhone, proxy: e.target.value })}
                    className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                  >
                    <option value="">Không gắn Proxy</option>
                    {proxies.map((px) => (
                      <option key={px.id} value={`${px.protocol}://${px.host}:${px.port}`}>
                        {px.name} ({px.host}:{px.port})
                      </option>
                    ))}
                  </select>
                </div>

                {newPhone.runtime === 'adb' && (
                  <div className="flex items-center gap-3">
                    <input
                      type="text"
                      placeholder="Nhập ADB Serial (VD: 127.0.0.1:6201 hoặc chọn từ danh sách quét)"
                      value={newPhone.adb_serial}
                      onChange={(e) => setNewPhone({ ...newPhone, adb_serial: e.target.value })}
                      className="flex-1 px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                    />
                  </div>
                )}

                <div className="flex items-center justify-between pt-1">
                  <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={newPhone.autoStart}
                      onChange={(e) => setNewPhone({ ...newPhone, autoStart: e.target.checked })}
                      className="accent-emerald-500"
                    />
                    Tự động khởi chạy ngay sau khi tạo
                  </label>
                  <div className="flex gap-2">
                    <button
                      type="button"
                      onClick={() => setShowNewPhone(false)}
                      className="px-4 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium"
                    >
                      Hủy
                    </button>
                    <button
                      type="submit"
                      disabled={busyId === 'create-phone'}
                      className="px-5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-xs font-semibold"
                    >
                      {busyId === 'create-phone' ? 'Đang tạo...' : 'Tạo máy'}
                    </button>
                  </div>
                </div>
              </form>
            )}

            {/* Detected ADB Devices Bar */}
            {adbDevices.length > 0 && (
              <div className="p-3.5 rounded-xl border border-cyan-500/20 bg-cyan-950/15">
                <div className="text-xs font-medium text-cyan-300 mb-2">
                  Thiết bị ADB đang kết nối ({adbDevices.length}):
                </div>
                <div className="flex flex-wrap gap-2">
                  {adbDevices.map((d) => {
                    const already = phones.some((p) => p.adb_serial === d.serial);
                    return (
                      <div
                        key={d.serial}
                        className="flex items-center gap-2 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 text-xs"
                      >
                        <span
                          className={`w-2 h-2 rounded-full ${
                            d.state === 'device' ? 'bg-emerald-400' : 'bg-amber-400'
                          }`}
                        />
                        <span className="font-mono text-slate-200">{d.serial}</span>
                        {d.model && <span className="text-slate-400">({d.model})</span>}
                        {!already && (
                          <button
                            onClick={() => handleAttachAdbDevice(d)}
                            className="ml-1 px-2 py-0.5 rounded bg-cyan-600/30 hover:bg-cyan-600/50 text-cyan-200 text-[11px]"
                          >
                            + Gắn
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {/* Phone Cards Grid */}
            {phones.length === 0 ? (
              <div className="p-10 text-center rounded-xl border border-dashed border-slate-800 text-slate-400 text-sm">
                {t.emptyPhones}
              </div>
            ) : (
              <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4">
                {phones.map((p) => (
                  <div
                    key={p.id}
                    className="p-4 rounded-xl border border-slate-800 bg-slate-900/60 hover:border-slate-700 transition flex flex-col justify-between gap-3"
                  >
                    <div>
                      <div className="flex items-center justify-between gap-2 mb-1.5">
                        <span className="font-semibold text-white truncate">{p.name}</span>
                        <span
                          className={`shrink-0 text-[11px] px-2 py-0.5 rounded-full font-medium ${
                            p.state === 'running'
                              ? 'bg-emerald-500/20 text-emerald-400 border border-emerald-500/30'
                              : 'bg-slate-800 text-slate-400'
                          }`}
                        >
                          {p.state === 'running' ? t.running : t.stopped}
                        </span>
                      </div>
                      <div className="text-xs text-slate-400 space-y-1">
                        <div>
                          Preset: <span className="text-slate-200">{p.preset}</span> • {p.country} ({p.carrier})
                        </div>
                        <div className="font-mono text-[11px] text-slate-500 truncate">
                          {p.runtime.toUpperCase()} • {p.adb_serial || 'auto'}
                        </div>
                        {p.proxy && (
                          <div className="text-[11px] text-cyan-400 truncate">Proxy: {p.proxy}</div>
                        )}
                      </div>
                    </div>

                    <div className="flex gap-2 pt-1">
                      <button
                        onClick={() => handleTogglePhone(p)}
                        disabled={busyId === p.id}
                        className={`flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg text-xs font-medium transition ${
                          p.state === 'running'
                            ? 'bg-amber-600/20 hover:bg-amber-600/30 text-amber-300 border border-amber-500/30'
                            : 'bg-emerald-600/20 hover:bg-emerald-600/30 text-emerald-300 border border-emerald-500/30'
                        }`}
                      >
                        {p.state === 'running' ? <Square className="w-3.5 h-3.5" /> : <Play className="w-3.5 h-3.5" />}
                        {p.state === 'running' ? t.stop : t.start}
                      </button>
                      <button
                        onClick={() => openControlDrawer(p)}
                        className="px-3 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs flex items-center gap-1.5"
                      >
                        <Sliders className="w-3.5 h-3.5" /> {t.control}
                      </button>
                      <button
                        onClick={() => handleDeletePhone(p)}
                        disabled={busyId === p.id}
                        className="p-2 rounded-lg bg-red-950/50 hover:bg-red-900/60 text-red-300"
                        title={t.delete}
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {/* TAB: BROWSER PROFILES */}
        {tab === 'profiles' && (
          <div className="space-y-5">
            <div className="flex items-center justify-between">
              <h2 className="text-xl font-semibold">{t.profiles}</h2>
              <button
                onClick={() => setShowNewProfile(!showNewProfile)}
                className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-sm font-medium"
              >
                <Plus className="w-4 h-4" /> {t.addProfile}
              </button>
            </div>

            {showNewProfile && (
              <form
                onSubmit={handleAddProfile}
                className="p-4 rounded-xl border border-emerald-500/30 bg-slate-900/80 grid grid-cols-1 md:grid-cols-4 gap-3"
              >
                <input
                  type="text"
                  placeholder="Tên hồ sơ (VD: Acc Facebook 01)"
                  value={newProfile.name}
                  onChange={(e) => setNewProfile({ ...newProfile, name: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <input
                  type="text"
                  placeholder="Thư mục (VD: default)"
                  value={newProfile.folder}
                  onChange={(e) => setNewProfile({ ...newProfile, folder: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <select
                  value={newProfile.proxy}
                  onChange={(e) => setNewProfile({ ...newProfile, proxy: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                >
                  <option value="">Không gắn Proxy</option>
                  {proxies.map((px) => (
                    <option key={px.id} value={`${px.protocol}://${px.host}:${px.port}`}>
                      {px.name} ({px.host}:{px.port})
                    </option>
                  ))}
                </select>
                <div className="flex gap-2">
                  <button type="submit" className="flex-1 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-sm font-medium">
                    Tạo hồ sơ
                  </button>
                  <button type="button" onClick={() => setShowNewProfile(false)} className="px-3 py-2 rounded-lg bg-slate-800 text-sm">
                    Hủy
                  </button>
                </div>
              </form>
            )}

            <div className="space-y-2.5">
              {profiles.length === 0 ? (
                <div className="p-8 text-center rounded-xl border border-dashed border-slate-800 text-slate-400 text-sm">
                  Chưa có hồ sơ trình duyệt nào. Bấm "Thêm hồ sơ" để tạo hồ sơ Chrome/Edge tách biệt cookie.
                </div>
              ) : (
                profiles.map((pr) => (
                  <div
                    key={pr.id}
                    className="flex flex-wrap items-center justify-between gap-3 p-4 rounded-xl border border-slate-800 bg-slate-900/60"
                  >
                    <div>
                      <div className="font-medium text-white flex items-center gap-2">
                        {pr.name}
                        <span
                          className={`text-[11px] px-2 py-0.5 rounded-full ${
                            pr.state === 'running' ? 'bg-emerald-500/20 text-emerald-400' : 'bg-slate-800 text-slate-400'
                          }`}
                        >
                          {pr.state === 'running' ? t.running : t.stopped}
                        </span>
                      </div>
                      <div className="text-xs text-slate-400 mt-1">
                        Thư mục: {pr.folder || 'default'} {pr.proxy ? `• Proxy: ${pr.proxy}` : ''}
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        onClick={() => handleToggleProfile(pr)}
                        className="px-3 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/30 text-emerald-300 text-xs font-medium flex items-center gap-1.5"
                      >
                        {pr.state === 'running' ? <Square className="w-3.5 h-3.5" /> : <Play className="w-3.5 h-3.5" />}
                        {pr.state === 'running' ? t.stop : t.start}
                      </button>
                      <button
                        onClick={() => handleBackupProfile(pr)}
                        className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs flex items-center gap-1.5"
                      >
                        <Archive className="w-3.5 h-3.5" /> {t.backup}
                      </button>
                      <button
                        onClick={() => handleDeleteProfile(pr)}
                        className="p-1.5 rounded-lg bg-red-950/50 hover:bg-red-900/60 text-red-300"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </div>
        )}

        {/* TAB: PROXIES */}
        {tab === 'proxies' && (
          <div className="space-y-5">
            <div className="flex items-center justify-between">
              <h2 className="text-xl font-semibold">{t.proxies}</h2>
              <button
                onClick={() => setShowNewProxy(!showNewProxy)}
                className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-sm font-medium"
              >
                <Plus className="w-4 h-4" /> {t.addProxy}
              </button>
            </div>

            {showNewProxy && (
              <form
                onSubmit={handleAddProxy}
                className="p-4 rounded-xl border border-emerald-500/30 bg-slate-900/80 grid grid-cols-1 md:grid-cols-3 lg:grid-cols-7 gap-3"
              >
                <input
                  type="text"
                  placeholder="Tên Proxy"
                  value={newProxy.name}
                  onChange={(e) => setNewProxy({ ...newProxy, name: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <select
                  value={newProxy.protocol}
                  onChange={(e) => setNewProxy({ ...newProxy, protocol: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                >
                  <option value="http">HTTP</option>
                  <option value="socks5">SOCKS5</option>
                </select>
                <input
                  type="text"
                  required
                  placeholder="Host / IP"
                  value={newProxy.host}
                  onChange={(e) => setNewProxy({ ...newProxy, host: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <input
                  type="number"
                  required
                  placeholder="Port"
                  value={newProxy.port}
                  onChange={(e) => setNewProxy({ ...newProxy, port: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <input
                  type="text"
                  placeholder="Username (tùy chọn)"
                  value={newProxy.username}
                  onChange={(e) => setNewProxy({ ...newProxy, username: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <input
                  type="password"
                  placeholder="Password (tùy chọn)"
                  value={newProxy.password}
                  onChange={(e) => setNewProxy({ ...newProxy, password: e.target.value })}
                  className="px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
                <button type="submit" className="py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-sm font-medium">
                  Lưu Proxy
                </button>
              </form>
            )}

            <div className="space-y-2.5">
              {proxies.length === 0 ? (
                <div className="p-8 text-center rounded-xl border border-dashed border-slate-800 text-slate-400 text-sm">
                  Chưa có Proxy nào.
                </div>
              ) : (
                proxies.map((px) => {
                  const st = proxyStatus[px.id];
                  return (
                    <div
                      key={px.id}
                      className="flex flex-wrap items-center justify-between gap-3 p-4 rounded-xl border border-slate-800 bg-slate-900/60"
                    >
                      <div>
                        <div className="font-medium text-white">{px.name}</div>
                        <div className="text-xs text-slate-400 font-mono mt-0.5">
                          {px.protocol}://{px.host}:{px.port}
                          {px.username ? ` (user: ${px.username})` : ''}
                        </div>
                        {st && (
                          <div className={`text-xs mt-1 ${st.ok ? 'text-emerald-400' : 'text-red-400'}`}>
                            {st.detail}
                          </div>
                        )}
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          onClick={() => handleCheckProxy(px)}
                          disabled={busyId === px.id}
                          className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium"
                        >
                          {busyId === px.id ? '...' : t.check}
                        </button>
                        <button
                          onClick={() => handleDeleteProxy(px)}
                          className="p-1.5 rounded-lg bg-red-950/50 hover:bg-red-900/60 text-red-300"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        )}

        {/* TAB: LOCAL API & MCP */}
        {tab === 'api' && (
          <div className="max-w-2xl space-y-4">
            <h2 className="text-xl font-semibold">{t.api}</h2>
            <div className="p-4 rounded-xl border border-amber-500/30 bg-amber-500/10 text-xs text-amber-200">
              {t.tokenWarn}
            </div>
            <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-4">
              <div>
                <div className="text-xs text-slate-400 mb-1.5">Local API Endpoint</div>
                <code className="block p-2.5 rounded-lg bg-slate-950 text-xs text-cyan-400">
                  http://127.0.0.1:{apiInfo.port}
                </code>
              </div>
              <div>
                <div className="text-xs text-slate-400 mb-1.5">Bearer / x-api-key</div>
                <div className="flex items-center gap-2">
                  <code className="flex-1 p-2.5 rounded-lg bg-slate-950 text-xs text-emerald-400 overflow-x-auto">
                    {apiInfo.token}
                  </code>
                  <button
                    onClick={() => copyText('token', apiInfo.token)}
                    className="flex items-center gap-1.5 px-3 py-2.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
                  >
                    {copiedKey === 'token' ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
                    {copiedKey === 'token' ? t.copied : 'Copy'}
                  </button>
                  <button
                    onClick={handleRegenToken}
                    className="flex items-center gap-1.5 px-3 py-2.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
                  >
                    <RefreshCw className="w-3.5 h-3.5" /> {t.regenToken}
                  </button>
                </div>
              </div>
              <div>
                <div className="text-xs text-slate-400 mb-1.5">MCP Config (Cursor / Antigravity)</div>
                <pre className="p-3 rounded-lg bg-slate-950 text-xs text-slate-300 overflow-x-auto">
                  {JSON.stringify(apiInfo.mcpConfig, null, 2)}
                </pre>
                <button
                  onClick={() => copyText('mcp', JSON.stringify(apiInfo.mcpConfig, null, 2))}
                  className="mt-2.5 flex items-center gap-2 px-3.5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-medium"
                >
                  {copiedKey === 'mcp' ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                  {copiedKey === 'mcp' ? t.copied : t.copyMcp}
                </button>
              </div>
              {apiInfo.dataRoot && (
                <div className="pt-2 border-t border-slate-800 text-xs text-slate-400">
                  Thư mục dữ liệu: <span className="font-mono text-slate-300">{apiInfo.dataRoot}</span>
                </div>
              )}
            </div>
          </div>
        )}

        {/* TAB: API DOCS */}
        {tab === 'docs' && (
          <div className="max-w-3xl space-y-4">
            <h2 className="text-xl font-semibold">{t.docs}</h2>
            <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-3 text-sm">
              <div className="text-xs text-slate-400">
                Mọi request gửi header <code className="text-emerald-400">Authorization: Bearer &lt;token&gt;</code> hoặc <code className="text-emerald-400">x-api-key</code>:
              </div>
              {[
                ['GET', '/v1/status', 'Trạng thái tổng quan (số phone, số profile đang chạy)'],
                ['GET', '/v1/adb/devices', 'Danh sách thiết bị ADB đang kết nối'],
                ['GET', '/v1/phone-presets', 'Danh sách preset phần cứng (POCO F6, Galaxy A52, S23 Ultra)'],
                ['GET', '/v1/phones', 'Danh sách điện thoại Android'],
                ['POST', '/v1/phones/{id}/start', 'Khởi chạy điện thoại Android'],
                ['POST', '/v1/phones/{id}/stop', 'Dừng điện thoại Android'],
                ['GET', '/v1/phones/{id}/screenshot', 'Chụp ảnh màn hình (trả về png_base64)'],
                ['POST', '/v1/phones/{id}/adb/tap', 'Chạm vào tọa độ {"x": 500, "y": 1000}'],
                ['POST', '/v1/phones/{id}/adb/swipe', 'Vuốt {"x1":500,"y1":1500,"x2":500,"y2":500,"duration_ms":300}'],
                ['POST', '/v1/phones/{id}/adb/text', 'Gõ văn bản ASCII {"text": "hello"}'],
                ['POST', '/v1/phones/{id}/adb/key', 'Nhấn phím cứng {"key": "home|back|recents|enter"}'],
                ['POST', '/v1/phones/{id}/adb/open-url', 'Mở đường dẫn {"url": "https://..."}'],
                ['GET', '/v1/profiles', 'Danh sách hồ sơ trình duyệt'],
                ['POST', '/v1/profiles/{id}/start', 'Mở cửa sổ trình duyệt tách biệt'],
                ['POST', '/v1/profiles/{id}/stop', 'Đóng hồ sơ trình duyệt'],
                ['GET', '/v1/proxies', 'Danh sách Proxy'],
              ].map(([method, path, desc]) => (
                <div key={path} className="flex items-start gap-3 py-1.5 border-b border-slate-800/70 last:border-0 text-xs">
                  <span
                    className={`w-12 text-center py-0.5 rounded font-mono font-bold ${
                      method === 'GET' ? 'bg-cyan-500/15 text-cyan-400' : 'bg-emerald-500/15 text-emerald-400'
                    }`}
                  >
                    {method}
                  </span>
                  <code className="text-slate-200 font-mono min-w-[230px]">{path}</code>
                  <span className="text-slate-400">{desc}</span>
                </div>
              ))}
            </div>
          </div>
        )}
      </main>

      {/* Remote Control Slide-over Drawer */}
      {activePhone && (
        <aside className="w-[380px] shrink-0 border-l border-slate-800 bg-slate-900/95 p-4 flex flex-col gap-3 overflow-y-auto">
          <div className="flex items-center justify-between border-b border-slate-800 pb-3">
            <div>
              <div className="font-semibold text-sm text-white">{activePhone.name}</div>
              <div className="text-[11px] text-slate-400 font-mono">{activePhone.adb_serial}</div>
            </div>
            <button
              onClick={() => setActivePhone(null)}
              className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {/* Live Screen Preview (Click to Tap) */}
          <div className="rounded-xl border border-slate-800 bg-slate-950 p-2 flex flex-col items-center">
            {screenshot ? (
              <img
                ref={imgRef}
                src={screenshot}
                alt="Phone Screen"
                onClick={handleScreenTap}
                className="max-h-[340px] rounded-lg cursor-crosshair select-none"
                title="Bấm trực tiếp lên ảnh để chạm (Tap) trên điện thoại"
              />
            ) : (
              <div className="h-44 flex items-center justify-center text-xs text-slate-500 text-center px-4">
                Bấm "Chụp màn hình" khi máy đã khởi động xong để xem & bấm trực tiếp.
              </div>
            )}
            <div className="flex items-center gap-2 w-full mt-2">
              <button
                onClick={() => refreshControlData(activePhone.id)}
                disabled={busyId === 'control-refresh'}
                className="flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
              >
                <Camera className="w-3.5 h-3.5 text-emerald-400" />
                {busyId === 'control-refresh' ? 'Đang tải...' : 'Chụp màn hình'}
              </button>
              <button
                onClick={() => handleSendKey('back')}
                className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                title="Back"
              >
                <ArrowLeft className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => handleSendKey('home')}
                className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                title="Home"
              >
                <Home className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => handleSendKey('recents')}
                className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                title="Recents"
              >
                <Layers className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {/* Device Info */}
          {deviceInfo && (
            <div className="p-3 rounded-xl border border-slate-800 bg-slate-950/70 text-[11px] space-y-1 text-slate-300">
              <div><span className="text-slate-500">Model:</span> {deviceInfo.manufacturer} {deviceInfo.model}</div>
              <div><span className="text-slate-500">Android:</span> {deviceInfo.android_version} (SDK {deviceInfo.sdk})</div>
              <div><span className="text-slate-500">Màn hình:</span> {deviceInfo.resolution} • Pin: {deviceInfo.battery}%</div>
              <div className="truncate"><span className="text-slate-500">Uptime:</span> {deviceInfo.uptime}</div>
            </div>
          )}

          {/* Quick Actions: APK & New Identity */}
          <div className="grid grid-cols-2 gap-2">
            <button
              onClick={handleInstallApk}
              disabled={busyId === 'apk'}
              className="flex items-center justify-center gap-1.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium"
            >
              <Download className="w-3.5 h-3.5 text-cyan-400" />
              {busyId === 'apk' ? 'Đang cài...' : 'Cài file APK'}
            </button>
            <button
              onClick={handleNewIdentity}
              className="flex items-center justify-center gap-1.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium"
            >
              <Fingerprint className="w-3.5 h-3.5 text-emerald-400" /> Đổi danh tính
            </button>
          </div>

          {identityInfo && (
            <div className="p-2.5 rounded-lg border border-emerald-500/20 bg-emerald-950/20 text-[11px] font-mono text-emerald-300 space-y-0.5">
              <div>IMEI: {identityInfo.imei}</div>
              <div>IMSI: {identityInfo.imsi}</div>
              <div>SIM: {identityInfo.operator_name} ({identityInfo.msisdn})</div>
            </div>
          )}

          {/* Send Text */}
          <form onSubmit={handleSendText} className="flex gap-1.5">
            <input
              type="text"
              placeholder="Gõ chữ vào máy..."
              value={inputText}
              onChange={(e) => setInputText(e.target.value)}
              className="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-xs"
            />
            <button type="submit" className="px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs">
              <Send className="w-3.5 h-3.5" />
            </button>
          </form>

          {/* Open URL */}
          <form onSubmit={handleOpenUrl} className="flex gap-1.5">
            <input
              type="text"
              placeholder="https://..."
              value={inputUrl}
              onChange={(e) => setInputUrl(e.target.value)}
              className="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-xs"
            />
            <button type="submit" className="px-3 py-1.5 rounded-lg bg-cyan-600 hover:bg-cyan-500 text-xs">
              <LinkIcon className="w-3.5 h-3.5" />
            </button>
          </form>
        </aside>
      )}
    </div>
  );
}
