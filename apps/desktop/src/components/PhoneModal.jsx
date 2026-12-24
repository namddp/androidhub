import { useState } from 'react';
import { X, Cpu, Smartphone, MapPin, Shield, Fingerprint, Package, RefreshCw, Zap } from 'lucide-react';

const COUNTRY_PRESETS = {
  JP: { label: 'JP — Nhật Bản', locale: 'ja-JP', tz: 'Asia/Tokyo', carrier: 'NTT DOCOMO', lat: 35.6762, lon: 139.6503 },
  US: { label: 'US — Hoa Kỳ', locale: 'en-US', tz: 'America/New_York', carrier: 'T-Mobile', lat: 40.7128, lon: -74.006 },
  VN: { label: 'VN — Việt Nam', locale: 'vi-VN', tz: 'Asia/Ho_Chi_Minh', carrier: 'Viettel', lat: 21.0278, lon: 105.8342 },
  KR: { label: 'KR — Hàn Quốc', locale: 'ko-KR', tz: 'Asia/Seoul', carrier: 'SKTelecom', lat: 37.5665, lon: 126.978 },
  SG: { label: 'SG — Singapore', locale: 'en-SG', tz: 'Asia/Singapore', carrier: 'Singtel', lat: 1.3521, lon: 103.8198 },
  GB: { label: 'GB — Vương quốc Anh', locale: 'en-GB', tz: 'Europe/London', carrier: 'EE', lat: 51.5074, lon: -0.1278 },
  DE: { label: 'DE — Đức', locale: 'de-DE', tz: 'Europe/Berlin', carrier: 'Telekom.de', lat: 52.52, lon: 13.405 },
  FR: { label: 'FR — Pháp', locale: 'fr-FR', tz: 'Europe/Paris', carrier: 'Orange F', lat: 48.8566, lon: 2.3522 },
  TH: { label: 'TH — Thái Lan', locale: 'th-TH', tz: 'Asia/Bangkok', carrier: 'AIS', lat: 13.7563, lon: 100.5018 },
  ID: { label: 'ID — Indonesia', locale: 'id-ID', tz: 'Asia/Jakarta', carrier: 'Telkomsel', lat: -6.2088, lon: 106.8456 },
  AU: { label: 'AU — Úc', locale: 'en-AU', tz: 'Australia/Sydney', carrier: 'Telstra', lat: -33.8688, lon: 151.2093 },
  CA: { label: 'CA — Canada', locale: 'en-CA', tz: 'America/Toronto', carrier: 'Rogers', lat: 43.6532, lon: -79.3832 },
};

export default function PhoneModal({
  mode, // 'create' | 'edit'
  initialPhone,
  presets,
  proxies,
  apps,
  vmStatus,
  onClose,
  onSaveCreate,
  onSaveEdit,
  onNewIdentity,
  onApplyIdentityLive,
  onRotateProxy,
  onApplyGps,
  onFollowNetwork,
  onInstallApkFromCatalog,
}) {
  const [tab, setTab] = useState('general');
  const defaultRuntime =
    initialPhone?.runtime || (vmStatus?.qemu_redroid_bootable ? 'qemu-redroid' : 'avd');
  const [form, setForm] = useState({
    name: initialPhone?.name || '',
    folder: initialPhone?.folder || '',
    tagsText: (() => {
      try {
        return JSON.parse(initialPhone?.tags || '[]').join(', ');
      } catch {
        return '';
      }
    })(),
    notes: initialPhone?.notes || '',
    runtime: defaultRuntime,
    adb_serial: initialPhone?.adb_serial || '',
    preset: initialPhone?.preset || 'poco-f6',
    platform:
      initialPhone?.platform || (defaultRuntime === 'qemu-redroid' ? 'android14-qemu' : 'android-35'),
    arm_mode: initialPhone?.arm_mode || 'ndk-arm64',
    uptime_days: initialPhone?.uptime_days ?? (10 + Math.floor(Math.random() * 21)),
    country: initialPhone?.country || 'JP',
    locale: initialPhone?.locale || 'ja-JP',
    timezone: initialPhone?.timezone || 'Asia/Tokyo',
    carrier: initialPhone?.carrier || 'NTT DOCOMO',
    proxy: initialPhone?.proxy || '',
    proxyRotationText: (() => {
      try {
        return JSON.parse(initialPhone?.proxy_rotation || '[]').join('\n');
      } catch {
        return '';
      }
    })(),
    gps_lat: initialPhone?.gps_lat ?? 35.6762,
    gps_lon: initialPhone?.gps_lon ?? 139.6503,
    autoStart: true,
  });

  const [simPreview, setSimPreview] = useState(() => {
    try {
      return JSON.parse(initialPhone?.sim_json || '{}');
    } catch {
      return {};
    }
  });

  const tabs = [
    { id: 'general', label: 'Thông tin chung', icon: Smartphone },
    { id: 'hardware', label: 'Phần cứng', icon: Cpu },
    { id: 'sim', label: 'SIM & Danh tính', icon: Fingerprint },
    { id: 'gps', label: 'GPS Vị trí', icon: MapPin },
    { id: 'proxy', label: 'Mạng & Proxy', icon: Shield },
    ...(mode === 'edit' ? [{ id: 'apps', label: 'Cài APK', icon: Package }] : []),
  ];

  const handleSubmit = async (e) => {
    e.preventDefault();
    const tagsArr = form.tagsText
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    const rotationArr = form.proxyRotationText
      .split('\n')
      .map((s) => s.trim())
      .filter(Boolean);
    const payload = {
      ...form,
      tags: JSON.stringify(tagsArr),
      proxy_rotation: JSON.stringify(rotationArr),
      gps_lat: Number(form.gps_lat) || 35.6762,
      gps_lon: Number(form.gps_lon) || 139.6503,
      uptime_days: Math.max(10, Math.min(30, Number(form.uptime_days) || 18)),
    };
    if (mode === 'create') {
      await onSaveCreate(payload);
    } else {
      await onSaveEdit(initialPhone.id, payload);
    }
  };

  const setCityPreset = (country, locale, tz, carrier, lat, lon) => {
    setForm((prev) => ({
      ...prev,
      country,
      locale,
      timezone: tz,
      carrier,
      gps_lat: lat,
      gps_lon: lon,
    }));
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4">
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-3xl rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl overflow-hidden flex flex-col max-h-[90vh]"
      >
        <div className="flex items-center justify-between px-5 py-4 border-b border-slate-800">
          <div>
            <h3 className="font-semibold text-base text-white">
              {mode === 'create' ? 'Tạo điện thoại mới' : `Cài đặt điện thoại — ${initialPhone.name}`}
            </h3>
            <p className="text-xs text-slate-400">
              Cấu hình phần cứng, SIM, GPS, Proxy và danh tính thiết bị độc lập
            </p>
          </div>
          <button type="button" onClick={onClose} className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400">
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Modal Tabs */}
        <div className="flex overflow-x-auto border-b border-slate-800 bg-slate-950/60 px-3">
          {tabs.map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setTab(item.id)}
                className={`flex items-center gap-1.5 px-3.5 py-2.5 text-xs font-medium border-b-2 whitespace-nowrap transition ${
                  active
                    ? 'border-emerald-500 text-emerald-400'
                    : 'border-transparent text-slate-400 hover:text-slate-200'
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                {item.label}
              </button>
            );
          })}
        </div>

        {/* Modal Body */}
        <div className="p-5 overflow-y-auto space-y-4 text-xs flex-1">
          {tab === 'general' && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              <div>
                <label className="block text-slate-400 mb-1">Tên máy</label>
                <input
                  type="text"
                  placeholder="VD: POCO F6 - TikTok JP 01"
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
              </div>
              <div>
                <label className="block text-slate-400 mb-1">Thư mục (Folder)</label>
                <input
                  type="text"
                  placeholder="VD: tiktok-jp, shopee..."
                  value={form.folder}
                  onChange={(e) => setForm({ ...form, folder: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
              </div>
              <div>
                <label className="block text-slate-400 mb-1">Tags (ngăn cách bằng dấu phẩy)</label>
                <input
                  type="text"
                  placeholder="vip, jp, farm"
                  value={form.tagsText}
                  onChange={(e) => setForm({ ...form, tagsText: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
              </div>
              <div>
                <label className="block text-slate-400 mb-1">Động cơ chạy (Runtime)</label>
                <select
                  value={form.runtime}
                  disabled={mode === 'edit'}
                  onChange={(e) => {
                    const rt = e.target.value;
                    setForm({
                      ...form,
                      runtime: rt,
                      platform: rt === 'qemu-redroid' ? 'android14-qemu' : 'android-35',
                    });
                  }}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm disabled:opacity-60"
                >
                  <option value="qemu-redroid">
                    QEMU-Redroid Android 14 ({vmStatus?.qemu_redroid_bootable ? 'Nhanh ~14s • Kernel 6.6.63 + LUKS — Sẵn sàng' : 'Chưa có bộ ảnh VM'})
                  </option>
                  <option value="avd">QEMU-AVD Android 15 (Google APIs • Resetprop)</option>
                  <option value="adb">Máy thật / ADB có sẵn</option>
                </select>
              </div>
              {form.runtime === 'adb' && (
                <div className="md:col-span-2">
                  <label className="block text-slate-400 mb-1">ADB Serial</label>
                  <input
                    type="text"
                    placeholder="VD: 127.0.0.1:6201 hoặc R3CW..."
                    value={form.adb_serial}
                    onChange={(e) => setForm({ ...form, adb_serial: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm font-mono"
                  />
                </div>
              )}
              <div className="md:col-span-2">
                <label className="block text-slate-400 mb-1">Ghi chú</label>
                <textarea
                  rows={2}
                  value={form.notes}
                  onChange={(e) => setForm({ ...form, notes: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                />
              </div>
            </div>
          )}

          {tab === 'hardware' && (
            <div className="space-y-4">
              <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                <div>
                  <label className="block text-slate-400 mb-1">Bộ dịch ARM (Native Bridge)</label>
                  <select
                    value={form.arm_mode}
                    onChange={(e) => setForm({ ...form, arm_mode: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                  >
                    <option value="ndk-arm64">ARM64 — libndk_translation (Khuyên dùng)</option>
                    <option value="houdini-arm32-64">ARM64 + ARM32 — Houdini / QEMU</option>
                    <option value="x86-only">x86_64 thuần (Tắt dịch ARM)</option>
                  </select>
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Phiên bản Android</label>
                  <select
                    value={form.platform}
                    disabled={mode === 'edit' || form.runtime === 'qemu-redroid'}
                    onChange={(e) => setForm({ ...form, platform: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 disabled:opacity-60"
                  >
                    {form.runtime === 'qemu-redroid' ? (
                      <option value="android14-qemu">Android 14 (QEMU-Redroid • Kernel 6.6.63 + LUKS)</option>
                    ) : (
                      <>
                        <option value="android-35">Android 15 (Google APIs • Root + Resetprop)</option>
                        <option value="android-37.0">Android 16/17 (Google Play Store)</option>
                      </>
                    )}
                  </select>
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Uptime thiết bị (10–30 ngày)</label>
                  <div className="flex gap-1.5">
                    <input
                      type="number"
                      min={10}
                      max={30}
                      value={form.uptime_days}
                      onChange={(e) => setForm({ ...form, uptime_days: e.target.value })}
                      className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => setForm({ ...form, uptime_days: 10 + Math.floor(Math.random() * 21) })}
                      className="px-2.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-400 shrink-0"
                      title="Random 10–30 ngày"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              </div>

              <label className="block text-slate-400">Chọn khuôn mẫu thiết bị (Preset)</label>
              <div className="grid grid-cols-1 gap-2.5">
                {presets.map((ps) => (
                  <label
                    key={ps.id}
                    className={`flex items-center justify-between p-3 rounded-xl border cursor-pointer ${
                      form.preset === ps.id
                        ? 'border-emerald-500 bg-emerald-500/10'
                        : 'border-slate-800 bg-slate-950/60 hover:border-slate-700'
                    }`}
                  >
                    <div className="flex items-center gap-3">
                      <input
                        type="radio"
                        name="preset"
                        checked={form.preset === ps.id}
                        onChange={() => setForm({ ...form, preset: ps.id })}
                        className="accent-emerald-500"
                      />
                      <div>
                        <div className="font-semibold text-white">{ps.label}</div>
                        <div className="text-slate-400">
                          {ps.resolution} • {ps.dpi} DPI • {ps.soc}
                        </div>
                      </div>
                    </div>
                  </label>
                ))}
              </div>
            </div>
          )}

          {tab === 'sim' && (
            <div className="space-y-4">
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-slate-400 mb-1">Quốc gia</label>
                  <select
                    value={form.country}
                    onChange={(e) => {
                      const c = e.target.value;
                      const cp = COUNTRY_PRESETS[c] || COUNTRY_PRESETS.JP;
                      setCityPreset(c, cp.locale, cp.tz, cp.carrier, cp.lat, cp.lon);
                    }}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                  >
                    {Object.entries(COUNTRY_PRESETS).map(([code, cp]) => (
                      <option key={code} value={code}>
                        {cp.label}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Nhà mạng (Carrier)</label>
                  <input
                    type="text"
                    value={form.carrier}
                    onChange={(e) => setForm({ ...form, carrier: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                  />
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Ngôn ngữ (Locale)</label>
                  <input
                    type="text"
                    value={form.locale}
                    onChange={(e) => setForm({ ...form, locale: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                  />
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Múi giờ (Timezone)</label>
                  <input
                    type="text"
                    value={form.timezone}
                    onChange={(e) => setForm({ ...form, timezone: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800"
                  />
                </div>
              </div>

              {mode === 'edit' && (
                <div className="p-3.5 rounded-xl border border-slate-800 bg-slate-950/70 space-y-2">
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <span className="font-medium text-slate-200">Thông số SIM / Modem hiện tại</span>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={async () => {
                          const res = await onNewIdentity(initialPhone.id);
                          if (res) setSimPreview(res);
                        }}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300"
                      >
                        <RefreshCw className="w-3 h-3" /> Đổi danh tính ngẫu nhiên
                      </button>
                      {onApplyIdentityLive && (
                        <button
                          type="button"
                          onClick={() => onApplyIdentityLive(initialPhone.id)}
                          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-300"
                        >
                          <Zap className="w-3 h-3" /> Áp dụng ngay vào máy đang chạy
                        </button>
                      )}
                    </div>
                  </div>
                  <div className="grid grid-cols-2 gap-1.5 font-mono text-[11px] text-slate-400">
                    <div>IMEI: <span className="text-slate-200">{simPreview.imei || 'chưa sinh'}</span></div>
                    <div>IMSI: <span className="text-slate-200">{simPreview.imsi || 'chưa sinh'}</span></div>
                    <div>ICCID: <span className="text-slate-200">{simPreview.iccid || 'chưa sinh'}</span></div>
                    <div>SĐT: <span className="text-slate-200">{simPreview.msisdn || 'chưa sinh'}</span></div>
                    <div>MAC: <span className="text-slate-200">{simPreview.mac || 'auto'}</span></div>
                    <div>Serial: <span className="text-slate-200">{simPreview.serial || 'auto'}</span></div>
                  </div>
                </div>
              )}
            </div>
          )}

          {tab === 'gps' && (
            <div className="space-y-4">
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  onClick={() => setForm({ ...form, gps_lat: 35.6762, gps_lon: 139.6503 })}
                  className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                >
                  🇯🇵 Tokyo (35.6762, 139.6503)
                </button>
                <button
                  type="button"
                  onClick={() => setForm({ ...form, gps_lat: 40.7128, gps_lon: -74.006 })}
                  className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                >
                  🇺🇸 New York (40.7128, -74.0060)
                </button>
                <button
                  type="button"
                  onClick={() => setForm({ ...form, gps_lat: 21.0278, gps_lon: 105.8342 })}
                  className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                >
                  🇻🇳 Hà Nội (21.0278, 105.8342)
                </button>
                <button
                  type="button"
                  onClick={() => setForm({ ...form, gps_lat: 10.8231, gps_lon: 106.6297 })}
                  className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700"
                >
                  🇻🇳 TP.HCM (10.8231, 106.6297)
                </button>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-slate-400 mb-1">Vĩ độ (Latitude)</label>
                  <input
                    type="number"
                    step="0.0001"
                    value={form.gps_lat}
                    onChange={(e) => setForm({ ...form, gps_lat: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono"
                  />
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">Kinh độ (Longitude)</label>
                  <input
                    type="number"
                    step="0.0001"
                    value={form.gps_lon}
                    onChange={(e) => setForm({ ...form, gps_lon: e.target.value })}
                    className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono"
                  />
                </div>
              </div>
              {mode === 'edit' && (
                <button
                  type="button"
                  onClick={() => onApplyGps(initialPhone.id, Number(form.gps_lat), Number(form.gps_lon))}
                  className="px-4 py-2 rounded-lg bg-cyan-600/25 hover:bg-cyan-600/40 text-cyan-200 font-medium"
                >
                  Gửi tọa độ GPS này vào máy đang chạy
                </button>
              )}
            </div>
          )}

          {tab === 'proxy' && (
            <div className="space-y-4">
              <div>
                <label className="block text-slate-400 mb-1">Chọn Proxy từ danh sách</label>
                <select
                  value={form.proxy}
                  onChange={(e) => setForm({ ...form, proxy: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-sm"
                >
                  <option value="">Direct (Không dùng Proxy)</option>
                  {proxies.map((px) => (
                    <option key={px.id} value={`${px.protocol}://${px.host}:${px.port}`}>
                      {px.name} — {px.protocol}://{px.host}:{px.port}
                      {px.country ? ` [${px.country}]` : ''}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-slate-400 mb-1">
                  Danh sách Proxy xoay (Proxy Rotation — mỗi dòng 1 URL)
                </label>
                <textarea
                  rows={3}
                  placeholder="http://1.2.3.4:8080&#10;socks5://5.6.7.8:1080"
                  value={form.proxyRotationText}
                  onChange={(e) => setForm({ ...form, proxyRotationText: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 font-mono text-xs"
                />
              </div>
              {mode === 'edit' && (
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => onFollowNetwork(initialPhone.id)}
                    className="px-4 py-2 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300 font-medium"
                  >
                    Khớp vùng / múi giờ / GPS tự động theo Proxy
                  </button>
                  {onRotateProxy && (
                    <button
                      type="button"
                      onClick={async () => {
                        const updated = await onRotateProxy(initialPhone.id);
                        if (updated) setForm((prev) => ({ ...prev, proxy: updated.proxy }));
                      }}
                      className="px-4 py-2 rounded-lg bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-300 font-medium"
                    >
                      Xoay sang Proxy kế tiếp
                    </button>
                  )}
                </div>
              )}
            </div>
          )}

          {tab === 'apps' && mode === 'edit' && (
            <div className="space-y-3">
              <div className="text-slate-400">
                Chọn ứng dụng từ Kho APK để cài trực tiếp lên máy này:
              </div>
              {apps.length === 0 ? (
                <div className="p-6 text-center rounded-xl border border-dashed border-slate-800 text-slate-500">
                  Kho APK đang trống. Hãy thêm file `.apk` ở mục "Kho APK" bên trái.
                </div>
              ) : (
                <div className="space-y-2">
                  {apps.map((a) => (
                    <div
                      key={a.id}
                      className="flex items-center justify-between p-3 rounded-xl border border-slate-800 bg-slate-950/60"
                    >
                      <div>
                        <div className="font-medium text-white">{a.name}</div>
                        <div className="text-[11px] text-slate-500">
                          {(a.size_bytes / (1024 * 1024)).toFixed(2)} MB
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => onInstallApkFromCatalog(a.id, [initialPhone.id])}
                        className="px-3 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300 font-medium"
                      >
                        Cài lên máy này
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between px-5 py-3.5 border-t border-slate-800 bg-slate-950/70 text-xs">
          {mode === 'create' ? (
            <label className="flex items-center gap-2 text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={form.autoStart}
                onChange={(e) => setForm({ ...form, autoStart: e.target.checked })}
                className="accent-emerald-500"
              />
              Tự động khởi chạy máy ngay sau khi tạo
            </label>
          ) : (
            <span className="text-slate-500 font-mono">ID: {initialPhone.id}</span>
          )}
          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
            >
              Hủy
            </button>
            <button
              type="submit"
              className="px-5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-semibold"
            >
              {mode === 'create' ? 'Tạo máy' : 'Lưu cấu hình'}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
