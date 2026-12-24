import { useState } from 'react';
import {
  X,
  ChevronDown,
  ChevronRight,
  RefreshCw,
  Zap,
  SlidersHorizontal,
  Package,
} from 'lucide-react';

const COUNTRY_PRESETS = {
  JP: { label: 'Nhật Bản (JP)', locale: 'ja-JP', tz: 'Asia/Tokyo', carrier: 'NTT DOCOMO', lat: 35.6762, lon: 139.6503 },
  VN: { label: 'Việt Nam (VN)', locale: 'vi-VN', tz: 'Asia/Ho_Chi_Minh', carrier: 'Viettel', lat: 21.0278, lon: 105.8342 },
  US: { label: 'Hoa Kỳ (US)', locale: 'en-US', tz: 'America/New_York', carrier: 'T-Mobile', lat: 40.7128, lon: -74.006 },
  KR: { label: 'Hàn Quốc (KR)', locale: 'ko-KR', tz: 'Asia/Seoul', carrier: 'SKTelecom', lat: 37.5665, lon: 126.978 },
  SG: { label: 'Singapore (SG)', locale: 'en-SG', tz: 'Asia/Singapore', carrier: 'Singtel', lat: 1.3521, lon: 103.8198 },
  TH: { label: 'Thái Lan (TH)', locale: 'th-TH', tz: 'Asia/Bangkok', carrier: 'AIS', lat: 13.7563, lon: 100.5018 },
  ID: { label: 'Indonesia (ID)', locale: 'id-ID', tz: 'Asia/Jakarta', carrier: 'Telkomsel', lat: -6.2088, lon: 106.8456 },
  GB: { label: 'Anh (GB)', locale: 'en-GB', tz: 'Europe/London', carrier: 'EE', lat: 51.5074, lon: -0.1278 },
  DE: { label: 'Đức (DE)', locale: 'de-DE', tz: 'Europe/Berlin', carrier: 'Telekom.de', lat: 52.52, lon: 13.405 },
  FR: { label: 'Pháp (FR)', locale: 'fr-FR', tz: 'Europe/Paris', carrier: 'Orange F', lat: 48.8566, lon: 2.3522 },
  AU: { label: 'Úc (AU)', locale: 'en-AU', tz: 'Australia/Sydney', carrier: 'Telstra', lat: -33.8688, lon: 151.2093 },
  CA: { label: 'Canada (CA)', locale: 'en-CA', tz: 'America/Toronto', carrier: 'Rogers', lat: 43.6532, lon: -79.3832 },
};

const PRESET_SHORT_NAME = {
  'poco-f6': 'POCO F6',
  'lab-d': 'S23 Ultra',
  'lab-a': 'Galaxy A52',
  'galaxy-a52': 'Galaxy A52',
  'galaxy-a52-5g': 'Galaxy A52',
};

const formatPresetShort = (ps) =>
  PRESET_SHORT_NAME[ps.id] ||
  ps.label.replace(/^Samsung\s+/i, '').replace(/\s*\(.*\)$/, '').trim();

export default function PhoneModal({
  mode, // 'create' | 'edit'
  initialPhone,
  phoneCount = 0,
  busy = false,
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
  const isEdit = mode === 'edit';
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [showApks, setShowApks] = useState(false);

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

  const applyCountry = (code) => {
    const cp = COUNTRY_PRESETS[code] || COUNTRY_PRESETS.JP;
    setForm((prev) => ({
      ...prev,
      country: code,
      locale: cp.locale,
      timezone: cp.tz,
      carrier: cp.carrier,
      gps_lat: cp.lat,
      gps_lon: cp.lon,
    }));
  };

  const suggestedName = `${(PRESET_SHORT_NAME[form.preset] || 'POCO F6').replace(/\s+/g, '-')}-${phoneCount + 1}`;

  const handleSubmit = async (e) => {
    e.preventDefault();
    if (busy) return;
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
      name: form.name.trim() || (isEdit ? initialPhone.name : suggestedName),
      tags: JSON.stringify(tagsArr),
      proxy_rotation: JSON.stringify(rotationArr),
      gps_lat: Number(form.gps_lat) || 35.6762,
      gps_lon: Number(form.gps_lon) || 139.6503,
      uptime_days: Math.max(10, Math.min(30, Number(form.uptime_days) || 18)),
    };
    if (isEdit) {
      await onSaveEdit(initialPhone.id, payload);
    } else {
      await onSaveCreate(payload);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-md rounded-xl border border-slate-800 bg-slate-900 shadow-2xl overflow-hidden flex flex-col max-h-[88vh]"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-slate-800">
          <div>
            <h3 className="font-semibold text-base text-white">
              {isEdit ? `Cài đặt — ${initialPhone.name}` : 'Thêm điện thoại mới'}
            </h3>
            <p className="text-[11px] text-slate-400">
              {isEdit
                ? 'Chỉnh nhanh thông tin máy hoặc mở tùy chọn nâng cao bên dưới'
                : 'Tự động gắn sẵn SIM, Wi-Fi, CH Play, Pin & Uptime ngẫu nhiên'}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400 hover:text-white transition"
            aria-label="Đóng"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Single Compact Form Body */}
        <div className="p-5 overflow-y-auto space-y-4 text-xs flex-1">
          {/* 1. Tên máy */}
          <div>
            <label className="block text-slate-300 font-medium mb-1.5">Tên điện thoại</label>
            <input
              type="text"
              autoFocus
              placeholder={`Để trống tự đặt: ${suggestedName}`}
              value={form.name}
              onChange={(e) => setForm({ ...form, name: e.target.value })}
              className="w-full px-3.5 py-2.5 rounded-lg bg-slate-950 border border-slate-800 focus:border-emerald-500 focus:outline-none text-sm text-white placeholder:text-slate-500"
            />
          </div>

          {/* 2. Dòng máy (3 nút chọn nhanh gọn trong 1 hàng) */}
          <div>
            <label className="block text-slate-300 font-medium mb-1.5">Dòng máy</label>
            <div className="grid grid-cols-3 gap-2">
              {presets.map((ps) => {
                const selected = form.preset === ps.id;
                const shortLabel = formatPresetShort(ps);
                return (
                  <button
                    key={ps.id}
                    type="button"
                    onClick={() => setForm({ ...form, preset: ps.id })}
                    className={`px-2.5 py-2 rounded-lg border text-center transition ${
                      selected
                        ? 'border-emerald-500 bg-emerald-500/15 text-emerald-300 font-semibold'
                        : 'border-slate-800 bg-slate-950 text-slate-300 hover:border-slate-700'
                    }`}
                  >
                    <div className="text-xs truncate">{shortLabel}</div>
                    <div className="text-[10px] text-slate-500 truncate">{ps.resolution}</div>
                  </button>
                );
              })}
            </div>
          </div>

          {/* 3. Quốc gia + Proxy cùng 1 hàng */}
          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="block text-slate-300 font-medium mb-1.5">Quốc gia / SIM</label>
              <select
                value={form.country}
                onChange={(e) => applyCountry(e.target.value)}
                className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 focus:border-emerald-500 focus:outline-none text-xs text-white"
              >
                {Object.entries(COUNTRY_PRESETS).map(([code, cp]) => (
                  <option key={code} value={code}>
                    {cp.label}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="block text-slate-300 font-medium mb-1.5">Proxy</label>
              <select
                value={form.proxy}
                onChange={(e) => setForm({ ...form, proxy: e.target.value })}
                className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 focus:border-emerald-500 focus:outline-none text-xs text-white"
              >
                <option value="">Không dùng (Direct)</option>
                {proxies.map((px) => (
                  <option key={px.id} value={`${px.protocol}://${px.host}:${px.port}`}>
                    {px.name} ({px.host}:{px.port})
                  </option>
                ))}
              </select>
            </div>
          </div>

          {/* Tác vụ nhanh chỉ hiện khi đang Sửa máy */}
          {isEdit && (
            <div className="flex flex-wrap gap-2 pt-1">
              <button
                type="button"
                onClick={async () => {
                  const res = await onNewIdentity(initialPhone.id);
                  if (res) setSimPreview(res);
                }}
                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300"
              >
                <RefreshCw className="w-3 h-3" /> Đổi IMEI/SIM mới
              </button>
              {onApplyIdentityLive && (
                <button
                  type="button"
                  onClick={() => onApplyIdentityLive(initialPhone.id)}
                  className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-300"
                >
                  <Zap className="w-3 h-3" /> Áp dụng nóng
                </button>
              )}
              <button
                type="button"
                onClick={() => onFollowNetwork(initialPhone.id)}
                className="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
              >
                Khớp vùng Proxy
              </button>
              {onRotateProxy && (
                <button
                  type="button"
                  onClick={async () => {
                    const updated = await onRotateProxy(initialPhone.id);
                    if (updated) setForm((prev) => ({ ...prev, proxy: updated.proxy }));
                  }}
                  className="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
                >
                  Xoay Proxy
                </button>
              )}
            </div>
          )}

          {/* 4. Gập gọn: Tùy chỉnh nâng cao (mặc định ĐÓNG để cực kỳ đơn giản) */}
          <div className="border-t border-slate-800/80 pt-3">
            <button
              type="button"
              onClick={() => setShowAdvanced((v) => !v)}
              className="flex items-center justify-between w-full text-left text-slate-400 hover:text-slate-200 transition py-0.5"
            >
              <span className="flex items-center gap-1.5 font-medium">
                <SlidersHorizontal className="w-3.5 h-3.5" />
                Tùy chỉnh nâng cao (Động cơ, Thư mục, Uptime, GPS...)
              </span>
              {showAdvanced ? <ChevronDown className="w-4 h-4" /> : <ChevronRight className="w-4 h-4" />}
            </button>

            {showAdvanced && (
              <div className="mt-3 space-y-3 p-3 rounded-lg bg-slate-950/70 border border-slate-800/80">
                <div className="grid grid-cols-2 gap-2.5">
                  <div>
                    <label className="block text-slate-400 mb-1">Động cơ chạy</label>
                    <select
                      value={form.runtime}
                      disabled={isEdit}
                      onChange={(e) => {
                        const rt = e.target.value;
                        setForm({
                          ...form,
                          runtime: rt,
                          platform: rt === 'qemu-redroid' ? 'android14-qemu' : 'android-35',
                        });
                      }}
                      className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 disabled:opacity-60"
                    >
                      <option value="qemu-redroid">QEMU Android 14 (Nhanh)</option>
                      <option value="avd">AVD Android 15</option>
                      <option value="adb">Máy thật / ADB</option>
                    </select>
                  </div>
                  <div>
                    <label className="block text-slate-400 mb-1">Uptime (10–30 ngày)</label>
                    <div className="flex gap-1">
                      <input
                        type="number"
                        min={10}
                        max={30}
                        value={form.uptime_days}
                        onChange={(e) => setForm({ ...form, uptime_days: e.target.value })}
                        className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => setForm({ ...form, uptime_days: 10 + Math.floor(Math.random() * 21) })}
                        className="px-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-400"
                        title="Random 10–30 ngày"
                      >
                        <RefreshCw className="w-3 h-3" />
                      </button>
                    </div>
                  </div>
                </div>

                {form.runtime === 'adb' && (
                  <div>
                    <label className="block text-slate-400 mb-1">ADB Serial</label>
                    <input
                      type="text"
                      placeholder="VD: 127.0.0.1:6201 hoặc R3CW..."
                      value={form.adb_serial}
                      onChange={(e) => setForm({ ...form, adb_serial: e.target.value })}
                      className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 font-mono"
                    />
                  </div>
                )}

                <div className="grid grid-cols-2 gap-2.5">
                  <div>
                    <label className="block text-slate-400 mb-1">Thư mục</label>
                    <input
                      type="text"
                      placeholder="VD: tiktok-jp"
                      value={form.folder}
                      onChange={(e) => setForm({ ...form, folder: e.target.value })}
                      className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                    />
                  </div>
                  <div>
                    <label className="block text-slate-400 mb-1">Bộ dịch ARM</label>
                    <select
                      value={form.arm_mode}
                      onChange={(e) => setForm({ ...form, arm_mode: e.target.value })}
                      className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                    >
                      <option value="ndk-arm64">ARM64 (Khuyên dùng)</option>
                      <option value="houdini-arm32-64">ARM64 + ARM32</option>
                      <option value="x86-only">Chỉ x86_64</option>
                    </select>
                  </div>
                </div>

                {isEdit && (
                  <>
                    <div className="grid grid-cols-2 gap-2.5">
                      <div>
                        <label className="block text-slate-400 mb-1">Nhà mạng</label>
                        <input
                          type="text"
                          value={form.carrier}
                          onChange={(e) => setForm({ ...form, carrier: e.target.value })}
                          className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                        />
                      </div>
                      <div>
                        <label className="block text-slate-400 mb-1">Múi giờ</label>
                        <input
                          type="text"
                          value={form.timezone}
                          onChange={(e) => setForm({ ...form, timezone: e.target.value })}
                          className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                        />
                      </div>
                      <div>
                        <label className="block text-slate-400 mb-1">Vĩ độ (GPS Lat)</label>
                        <input
                          type="number"
                          step="0.0001"
                          value={form.gps_lat}
                          onChange={(e) => setForm({ ...form, gps_lat: e.target.value })}
                          className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 font-mono"
                        />
                      </div>
                      <div>
                        <label className="block text-slate-400 mb-1">Kinh độ (GPS Lon)</label>
                        <input
                          type="number"
                          step="0.0001"
                          value={form.gps_lon}
                          onChange={(e) => setForm({ ...form, gps_lon: e.target.value })}
                          className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 font-mono"
                        />
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onApplyGps(initialPhone.id, Number(form.gps_lat), Number(form.gps_lon))}
                      className="w-full py-1.5 rounded-lg bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-200 font-medium"
                    >
                      Gửi tọa độ GPS này vào máy đang chạy
                    </button>
                    <div className="grid grid-cols-2 gap-1 font-mono text-[10px] text-slate-400 pt-1 border-t border-slate-800">
                      <div>IMEI: <span className="text-slate-200">{simPreview.imei || 'auto'}</span></div>
                      <div>IMSI: <span className="text-slate-200">{simPreview.imsi || 'auto'}</span></div>
                      <div>ICCID: <span className="text-slate-200">{simPreview.iccid || 'auto'}</span></div>
                      <div>Serial: <span className="text-slate-200">{simPreview.serial || 'auto'}</span></div>
                    </div>
                  </>
                )}

                <div>
                  <label className="block text-slate-400 mb-1">Ghi chú</label>
                  <input
                    type="text"
                    placeholder="Ghi chú ngắn (tùy chọn)"
                    value={form.notes}
                    onChange={(e) => setForm({ ...form, notes: e.target.value })}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                  />
                </div>
              </div>
            )}

            {/* Mục cài APK nhanh khi sửa máy */}
            {isEdit && (
              <div className="mt-2 pt-2 border-t border-slate-800/60">
                <button
                  type="button"
                  onClick={() => setShowApks((v) => !v)}
                  className="flex items-center justify-between w-full text-left text-slate-400 hover:text-slate-200 transition py-0.5"
                >
                  <span className="flex items-center gap-1.5 font-medium">
                    <Package className="w-3.5 h-3.5" />
                    Cài APK từ Kho ({apps.length})
                  </span>
                  {showApks ? <ChevronDown className="w-4 h-4" /> : <ChevronRight className="w-4 h-4" />}
                </button>
                {showApks && (
                  <div className="mt-2 space-y-1.5">
                    {apps.length === 0 ? (
                      <div className="p-3 text-center rounded-lg border border-dashed border-slate-800 text-slate-500">
                        Kho APK đang trống.
                      </div>
                    ) : (
                      apps.map((a) => (
                        <div
                          key={a.id}
                          className="flex items-center justify-between px-3 py-2 rounded-lg border border-slate-800 bg-slate-950/70"
                        >
                          <span className="text-slate-200 truncate">{a.name}</span>
                          <button
                            type="button"
                            onClick={() => onInstallApkFromCatalog(a.id, [initialPhone.id])}
                            className="px-2.5 py-1 rounded bg-emerald-600/25 hover:bg-emerald-600/40 text-emerald-300 shrink-0"
                          >
                            Cài
                          </button>
                        </div>
                      ))
                    )}
                  </div>
                )}
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between px-5 py-3.5 border-t border-slate-800 bg-slate-950/70 text-xs">
          {!isEdit ? (
            <label className="flex items-center gap-2 text-slate-300 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={form.autoStart}
                onChange={(e) => setForm({ ...form, autoStart: e.target.checked })}
                className="accent-emerald-500"
              />
              Mở máy luôn
            </label>
          ) : (
            <span className="text-slate-500 font-mono text-[11px] truncate max-w-[160px]">
              ID: {initialPhone.id.slice(0, 8)}
            </span>
          )}
          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="px-3.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200"
            >
              Hủy
            </button>
            <button
              type="submit"
              disabled={busy}
              className="px-5 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 disabled:opacity-60 text-white font-semibold"
            >
              {busy ? 'Đang tạo...' : isEdit ? 'Lưu' : 'Tạo máy'}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
