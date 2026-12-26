import { useEffect, useState } from 'react';
import {
  LayoutGrid,
  RefreshCw,
  Home,
  ArrowLeft,
  Layers,
  Send,
  Link as LinkIcon,
  MousePointer,
  Hand,
  ArrowUp,
  ArrowDown,
  Radio,
  Power,
  ShieldCheck,
} from 'lucide-react';

export default function SyncPanel({
  phones,
  selectedIds,
  setSelectedIds,
  windows,
  liveSync,
  onSetLiveSync,
  onRefreshWindows,
  onArrange,
  onSyncAction,
}) {
  const [columns, setColumns] = useState(3);
  const [textVal, setTextVal] = useState('');
  const [urlVal, setUrlVal] = useState('https://google.com');
  const [tapCoords, setTapCoords] = useState('540, 1200');

  const runningPhones = phones.filter((p) => p.state === 'running' && p.adb_serial);
  const [masterSerial, setMasterSerial] = useState(liveSync?.master_serial || '');
  const [slaveSerials, setSlaveSerials] = useState(liveSync?.slave_serials || []);
  const [humanize, setHumanize] = useState(liveSync?.humanize ?? true);

  useEffect(() => {
    if (liveSync?.enabled) {
      setMasterSerial(liveSync.master_serial || '');
      setSlaveSerials(liveSync.slave_serials || []);
      setHumanize(liveSync.humanize ?? true);
    } else if (!masterSerial && runningPhones.length > 0) {
      const first = runningPhones[0].adb_serial;
      setMasterSerial(first);
      setSlaveSerials(runningPhones.slice(1).map((p) => p.adb_serial));
    }
  }, [liveSync?.enabled, liveSync?.master_serial, phones.length]);

  const toggleSelected = (id) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const toggleSlave = (serial) => {
    setSlaveSerials((prev) =>
      prev.includes(serial) ? prev.filter((s) => s !== serial) : [...prev, serial]
    );
  };

  const handleMasterChange = (newMaster) => {
    setMasterSerial(newMaster);
    setSlaveSerials((prev) => prev.filter((s) => s !== newMaster));
    if (liveSync?.enabled) {
      const nextSlaves = slaveSerials.filter((s) => s !== newMaster);
      onSetLiveSync({
        enabled: nextSlaves.length > 0,
        master_serial: newMaster,
        slave_serials: nextSlaves,
        humanize,
      });
    }
  };

  const handleToggleLiveSync = () => {
    if (liveSync?.enabled) {
      onSetLiveSync({
        enabled: false,
        master_serial: masterSerial,
        slave_serials: slaveSerials,
        humanize,
      });
      return;
    }
    const cleanSlaves = slaveSerials.filter((s) => s && s !== masterSerial);
    onSetLiveSync({
      enabled: true,
      master_serial: masterSerial,
      slave_serials: cleanSlaves,
      humanize,
    });
  };

  const isLiveOn = Boolean(liveSync?.enabled);
  const candidateSlaves = runningPhones.filter((p) => p.adb_serial !== masterSerial);

  return (
    <div className="space-y-6">
      {/* Real-Time Master -> Slaves Live Mirror Sync */}
      <div
        className={`p-5 rounded-xl border space-y-4 transition-colors ${
          isLiveOn
            ? 'border-emerald-500/60 bg-emerald-950/20'
            : 'border-slate-800 bg-slate-900/60'
        }`}
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <Radio className={`w-4 h-4 ${isLiveOn ? 'text-emerald-400 animate-pulse' : 'text-cyan-400'}`} />
              <h3 className="font-semibold text-base text-white">
                Đồng bộ thao tác trực tiếp (Máy chính → Máy phụ)
              </h3>
              {isLiveOn && (
                <span className="px-2 py-0.5 rounded-full bg-emerald-500/20 border border-emerald-500/40 text-emerald-300 text-[11px] font-medium">
                  Đang đồng bộ {(liveSync?.slave_serials || []).length} máy phụ
                </span>
              )}
            </div>
            <p className="text-xs text-slate-400">
              Bấm chuột, vuốt, lăn bánh xe, gõ bàn phím, dán Ctrl+V hoặc bấm Back/Home trên cửa sổ <b>Máy chính</b> — mọi <b>Máy phụ</b> sẽ tự động chạy theo ngay lập tức.
            </p>
          </div>
          <button
            onClick={handleToggleLiveSync}
            disabled={!isLiveOn && (!masterSerial || slaveSerials.filter((s) => s !== masterSerial).length === 0)}
            className={`flex items-center gap-2 px-4 py-2 rounded-lg text-xs font-semibold transition-colors disabled:opacity-40 disabled:cursor-not-allowed ${
              isLiveOn
                ? 'bg-amber-600 hover:bg-amber-500 text-white'
                : 'bg-emerald-600 hover:bg-emerald-500 text-white'
            }`}
          >
            <Power className="w-3.5 h-3.5" />
            {isLiveOn ? 'Tắt đồng bộ trực tiếp' : 'Bật đồng bộ trực tiếp'}
          </button>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
          <div className="space-y-2">
            <label className="text-xs font-medium text-slate-300 block">
              1. Chọn Máy chính (Master — máy bạn trực tiếp bấm)
            </label>
            <select
              value={masterSerial}
              onChange={(e) => handleMasterChange(e.target.value)}
              className="w-full px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-xs text-slate-200"
            >
              <option value="">-- Chọn máy đang chạy --</option>
              {runningPhones.map((p) => (
                <option key={p.id} value={p.adb_serial}>
                  {p.name} ({p.adb_serial})
                </option>
              ))}
            </select>

            <label className="flex items-center gap-2 pt-1 text-xs text-slate-300 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={humanize}
                onChange={(e) => {
                  const val = e.target.checked;
                  setHumanize(val);
                  if (isLiveOn) {
                    onSetLiveSync({
                      enabled: true,
                      master_serial: masterSerial,
                      slave_serials: slaveSerials.filter((s) => s !== masterSerial),
                      humanize: val,
                    });
                  }
                }}
                className="accent-emerald-500"
              />
              <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
              <span>Lệch tọa độ & lực chạm tự nhiên trên từng máy phụ (chống phát hiện bot)</span>
            </label>
          </div>

          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-slate-300">
                2. Chọn các Máy phụ chạy theo ({slaveSerials.filter((s) => s !== masterSerial).length})
              </span>
              {candidateSlaves.length > 0 && (
                <button
                  onClick={() => setSlaveSerials(candidateSlaves.map((p) => p.adb_serial))}
                  className="text-xs text-emerald-400 hover:underline"
                >
                  Chọn tất cả máy đang chạy
                </button>
              )}
            </div>
            <div className="space-y-1.5 max-h-32 overflow-y-auto">
              {candidateSlaves.length === 0 ? (
                <div className="p-2.5 rounded-lg bg-slate-950/60 border border-slate-800/80 text-xs text-slate-500">
                  Cần mở ít nhất 2 máy đang chạy (running) để đồng bộ trực tiếp Máy chính → Máy phụ.
                </div>
              ) : (
                candidateSlaves.map((p) => (
                  <label
                    key={p.id}
                    className="flex items-center justify-between px-3 py-2 rounded-lg bg-slate-950/70 border border-slate-800/80 text-xs cursor-pointer"
                  >
                    <span className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        checked={slaveSerials.includes(p.adb_serial)}
                        onChange={() => toggleSlave(p.adb_serial)}
                        className="accent-emerald-500"
                      />
                      <span className="font-medium text-slate-200">{p.name}</span>
                      <span className="font-mono text-slate-500">{p.adb_serial}</span>
                    </span>
                    <span className="text-emerald-400 text-[11px]">running</span>
                  </label>
                ))
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Arrange Windows Card */}
      <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="font-semibold text-base text-white">Sắp xếp lưới cửa sổ điện thoại</h3>
            <p className="text-xs text-slate-400">
              Tự động xếp gọn các cửa sổ điện thoại AndroidHub đúng tỷ lệ dọc 9:20 trên màn hình (không đụng app ngoài)
            </p>
          </div>
          <div className="flex items-center gap-2">
            <select
              value={columns}
              onChange={(e) => setColumns(Number(e.target.value))}
              className="px-3 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-xs"
            >
              <option value={2}>2 cột</option>
              <option value={3}>3 cột</option>
              <option value={4}>4 cột</option>
              <option value={5}>5 cột</option>
            </select>
            <button
              onClick={onRefreshWindows}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
            >
              <RefreshCw className="w-3.5 h-3.5" /> Quét cửa sổ
            </button>
            <button
              onClick={() => onArrange(columns)}
              className="flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold text-white"
            >
              <LayoutGrid className="w-3.5 h-3.5" /> Xếp lưới ngay
            </button>
          </div>
        </div>

        <div className="text-xs text-slate-400">
          Cửa sổ AndroidHub đang mở ({windows.length}):
          <div className="flex flex-wrap gap-2 mt-2">
            {windows.length === 0 ? (
              <span className="text-slate-500">Chưa phát hiện cửa sổ AndroidHub nào đang mở.</span>
            ) : (
              windows.map((w) => (
                <span key={w.hwnd} className="px-2.5 py-1 rounded bg-slate-950 border border-slate-800 text-slate-300 font-mono">
                  {w.title}
                </span>
              ))
            )}
          </div>
        </div>
      </div>

      {/* Multi-Device Synchronized Action (Parallel) */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-3">
          <div className="flex items-center justify-between">
            <h3 className="font-semibold text-sm text-white">Chọn máy gửi lệnh đồng loạt ({selectedIds.length})</h3>
            <button
              onClick={() => setSelectedIds(phones.map((p) => p.id))}
              className="text-xs text-emerald-400 hover:underline"
            >
              Chọn tất cả
            </button>
          </div>
          <div className="space-y-1.5 max-h-64 overflow-y-auto">
            {phones.map((p) => (
              <label
                key={p.id}
                className="flex items-center justify-between p-2.5 rounded-lg bg-slate-950/70 border border-slate-800/80 text-xs cursor-pointer"
              >
                <span className="flex items-center gap-2.5">
                  <input
                    type="checkbox"
                    checked={selectedIds.includes(p.id)}
                    onChange={() => toggleSelected(p.id)}
                    className="accent-emerald-500"
                  />
                  <span className="font-medium text-slate-200">{p.name}</span>
                  <span className="font-mono text-slate-500">{p.adb_serial}</span>
                </span>
                <span className={p.state === 'running' ? 'text-emerald-400' : 'text-slate-500'}>
                  {p.state}
                </span>
              </label>
            ))}
          </div>
        </div>

        <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-4">
          <h3 className="font-semibold text-sm text-white">Gửi lệnh song song tới các máy đã chọn</h3>
          <div className="flex flex-wrap gap-2">
            <button
              onClick={() => onSyncAction('key', 'back')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
            >
              <ArrowLeft className="w-3.5 h-3.5" /> Back đồng loạt
            </button>
            <button
              onClick={() => onSyncAction('key', 'home')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
            >
              <Home className="w-3.5 h-3.5" /> Home đồng loạt
            </button>
            <button
              onClick={() => onSyncAction('key', 'recents')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
            >
              <Layers className="w-3.5 h-3.5" /> Đa nhiệm đồng loạt
            </button>
            <button
              onClick={() => onSyncAction('human-swipe', '540,1850,540,580,320')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300 text-xs font-medium"
              title="Vuốt cong Bezier song song + lệch nhịp ngẫu nhiên giữa các máy"
            >
              <ArrowUp className="w-3.5 h-3.5" /> Lướt lên (Bezier)
            </button>
            <button
              onClick={() => onSyncAction('human-swipe', '540,620,540,1850,330')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-300 text-xs font-medium"
            >
              <ArrowDown className="w-3.5 h-3.5" /> Vuốt xuống (Bezier)
            </button>
          </div>

          <div className="flex gap-2">
            <input
              type="text"
              placeholder="Nhập văn bản gửi đồng loạt..."
              value={textVal}
              onChange={(e) => setTextVal(e.target.value)}
              className="flex-1 px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-xs"
            />
            <button
              onClick={() => {
                if (textVal.trim()) onSyncAction('text', textVal);
              }}
              className="px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-medium flex items-center gap-1.5"
            >
              <Send className="w-3.5 h-3.5" /> Gõ
            </button>
          </div>

          <div className="flex gap-2">
            <input
              type="text"
              placeholder="https://..."
              value={urlVal}
              onChange={(e) => setUrlVal(e.target.value)}
              className="flex-1 px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-xs"
            />
            <button
              onClick={() => {
                if (urlVal.trim()) onSyncAction('open-url', urlVal.trim());
              }}
              className="px-4 py-2 rounded-lg bg-cyan-600 hover:bg-cyan-500 text-xs font-medium flex items-center gap-1.5"
            >
              <LinkIcon className="w-3.5 h-3.5" /> Mở URL
            </button>
          </div>

          <div className="flex gap-2">
            <input
              type="text"
              placeholder="Tọa độ x,y (VD: 540, 1200)"
              value={tapCoords}
              onChange={(e) => setTapCoords(e.target.value)}
              className="flex-1 px-3 py-2 rounded-lg bg-slate-950 border border-slate-800 text-xs font-mono"
            />
            <button
              onClick={() => onSyncAction('human-tap', tapCoords)}
              className="px-3.5 py-2 rounded-lg bg-emerald-600/25 hover:bg-emerald-600/40 text-emerald-200 text-xs font-medium flex items-center gap-1.5"
              title="Chạm người thật qua evdev MT + lệch tọa độ & lệch nhịp"
            >
              <Hand className="w-3.5 h-3.5" /> Chạm người thật
            </button>
            <button
              onClick={() => onSyncAction('tap', tapCoords)}
              className="px-3 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium flex items-center gap-1.5"
            >
              <MousePointer className="w-3.5 h-3.5 text-slate-400" /> ADB
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
