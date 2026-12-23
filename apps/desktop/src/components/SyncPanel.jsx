import { useState } from 'react';
import { LayoutGrid, RefreshCw, Home, ArrowLeft, Layers, Send, Link as LinkIcon, MousePointer, Hand, ArrowUp, ArrowDown } from 'lucide-react';

export default function SyncPanel({
  phones,
  selectedIds,
  setSelectedIds,
  windows,
  onRefreshWindows,
  onArrange,
  onSyncAction,
}) {
  const [columns, setColumns] = useState(3);
  const [textVal, setTextVal] = useState('');
  const [urlVal, setUrlVal] = useState('https://google.com');
  const [tapCoords, setTapCoords] = useState('540, 1200');

  const toggle = (id) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  return (
    <div className="space-y-6">
      {/* Arrange Windows Card */}
      <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="font-semibold text-base text-white">Sắp xếp lưới cửa sổ điện thoại</h3>
            <p className="text-xs text-slate-400">
              Tự động chia đều vị trí các cửa sổ Emulator / scrcpy trên màn hình bằng Win32 API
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
          Cửa sổ Android đang mở ({windows.length}):
          <div className="flex flex-wrap gap-2 mt-2">
            {windows.length === 0 ? (
              <span className="text-slate-500">Chưa phát hiện cửa sổ Emulator / scrcpy nào đang mở.</span>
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

      {/* Multi-Device Synchronized Action */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="p-5 rounded-xl border border-slate-800 bg-slate-900/60 space-y-3">
          <div className="flex items-center justify-between">
            <h3 className="font-semibold text-sm text-white">Chọn máy nhận thao tác đồng bộ ({selectedIds.length})</h3>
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
                    onChange={() => toggle(p.id)}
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
          <h3 className="font-semibold text-sm text-white">Gửi lệnh đồng loạt tới các máy đã chọn</h3>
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
              onClick={() => onSyncAction('human-swipe', '600,2050,600,650,350')}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300 text-xs font-medium"
              title="Vuốt cong Bezier + lệch nhịp ngẫu nhiên giữa các máy"
            >
              <ArrowUp className="w-3.5 h-3.5" /> Lướt lên (Bezier)
            </button>
            <button
              onClick={() => onSyncAction('human-swipe', '600,700,600,2050,360')}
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
