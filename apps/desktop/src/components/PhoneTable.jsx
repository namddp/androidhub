import {
  Play,
  Square,
  Settings,
  Sliders,
  Trash2,
  Search,
  LayoutGrid,
  Plus,
  Wifi,
  CheckSquare,
  Package,
  Monitor,
} from 'lucide-react';

export default function PhoneTable({
  phones,
  adbDevices,
  selectedIds,
  setSelectedIds,
  search,
  setSearch,
  folderFilter,
  setFolderFilter,
  statusFilter,
  setStatusFilter,
  busyId,
  onOpenCreate,
  onOpenEdit,
  onTogglePhone,
  onDeletePhone,
  onOpenControl,
  onOpenScreen,
  onScanAdb,
  onAttachAdb,
  onBatchAction,
  onArrangeGrid,
  onGoApk,
}) {
  const folders = Array.from(new Set(phones.map((p) => p.folder).filter(Boolean)));

  const filtered = phones.filter((p) => {
    const q = search.trim().toLowerCase();
    const matchText =
      !q ||
      p.name.toLowerCase().includes(q) ||
      p.preset.toLowerCase().includes(q) ||
      p.adb_serial.toLowerCase().includes(q) ||
      p.notes.toLowerCase().includes(q);
    const matchFolder = !folderFilter || p.folder === folderFilter;
    const matchStatus = !statusFilter || p.state === statusFilter;
    return matchText && matchFolder && matchStatus;
  });

  const allSelected =
    filtered.length > 0 && filtered.every((p) => selectedIds.includes(p.id));

  const toggleAll = () => {
    if (allSelected) {
      setSelectedIds([]);
    } else {
      setSelectedIds(filtered.map((p) => p.id));
    }
  };

  const toggleOne = (id) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  return (
    <div className="space-y-4">
      {/* Top Action & Filter Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2 flex-1 min-w-[280px]">
          <div className="relative flex-1 max-w-xs">
            <Search className="w-3.5 h-3.5 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              placeholder="Tìm tên máy, preset, serial..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-slate-900 border border-slate-800 text-xs focus:border-emerald-500 outline-none"
            />
          </div>
          <select
            value={folderFilter}
            onChange={(e) => setFolderFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 text-xs text-slate-300"
          >
            <option value="">Tất cả thư mục</option>
            {folders.map((f) => (
              <option key={f} value={f}>
                📁 {f}
              </option>
            ))}
          </select>
          <select
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-800 text-xs text-slate-300"
          >
            <option value="">Mọi trạng thái</option>
            <option value="running">Đang chạy</option>
            <option value="stopped">Đã dừng</option>
          </select>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={onArrangeGrid}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium text-slate-200"
            title="Tự động xếp lưới các cửa sổ máy ảo / scrcpy"
          >
            <LayoutGrid className="w-3.5 h-3.5 text-cyan-400" /> Xếp lưới
          </button>
          <button
            onClick={onScanAdb}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium text-slate-200"
          >
            <Wifi className="w-3.5 h-3.5 text-emerald-400" /> Quét ADB ({adbDevices.length})
          </button>
          <button
            onClick={onOpenCreate}
            className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold text-white"
          >
            <Plus className="w-3.5 h-3.5" /> Thêm điện thoại
          </button>
        </div>
      </div>

      {/* Batch Action Bar when checkboxes selected */}
      {selectedIds.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border border-emerald-500/30 bg-emerald-950/25 text-xs">
          <div className="flex items-center gap-2 text-emerald-300 font-medium">
            <CheckSquare className="w-4 h-4" />
            Đã chọn {selectedIds.length} máy
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              onClick={() => onBatchAction('start')}
              className="px-2.5 py-1 rounded bg-emerald-600/25 hover:bg-emerald-600/40 text-emerald-200 flex items-center gap-1"
            >
              <Play className="w-3 h-3" /> Mở hàng loạt
            </button>
            <button
              onClick={() => onBatchAction('stop')}
              className="px-2.5 py-1 rounded bg-amber-600/25 hover:bg-amber-600/40 text-amber-200 flex items-center gap-1"
            >
              <Square className="w-3 h-3" /> Dừng hàng loạt
            </button>
            <button
              onClick={onGoApk}
              className="px-2.5 py-1 rounded bg-cyan-600/25 hover:bg-cyan-600/40 text-cyan-200 flex items-center gap-1"
            >
              <Package className="w-3 h-3" /> Cài APK hàng loạt
            </button>
            <button
              onClick={() => onBatchAction('delete')}
              className="px-2.5 py-1 rounded bg-red-600/25 hover:bg-red-600/40 text-red-200 flex items-center gap-1"
            >
              <Trash2 className="w-3 h-3" /> Xóa đã chọn
            </button>
          </div>
        </div>
      )}

      {/* Quick Attach ADB Devices Ribbon */}
      {adbDevices.length > 0 && (
        <div className="p-3 rounded-xl border border-slate-800 bg-slate-900/50">
          <div className="text-[11px] font-medium text-cyan-300 mb-2">
            Thiết bị ADB đang kết nối ({adbDevices.length}) — bấm "+ Gắn" để quản lý trong bảng:
          </div>
          <div className="flex flex-wrap gap-1.5">
            {adbDevices.map((d) => {
              const attached = phones.some((p) => p.adb_serial === d.serial);
              return (
                <div
                  key={d.serial}
                  className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-slate-950 border border-slate-800 text-[11px]"
                >
                  <span
                    className={`w-1.5 h-1.5 rounded-full ${
                      d.state === 'device' ? 'bg-emerald-400' : 'bg-amber-400'
                    }`}
                  />
                  <span className="font-mono text-slate-200">{d.serial}</span>
                  {d.model && <span className="text-slate-500">{d.model}</span>}
                  {!attached && (
                    <button
                      onClick={() => onAttachAdb(d)}
                      className="ml-1 px-1.5 py-0.5 rounded bg-cyan-600/30 hover:bg-cyan-600/50 text-cyan-200"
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

      {/* QTV-Style High-Density Data Table */}
      <div className="rounded-xl border border-slate-800/90 bg-slate-900/40 overflow-x-auto">
        <table className="w-full text-left border-collapse">
          <thead>
            <tr className="border-b border-slate-800 text-[11px] uppercase tracking-wider text-slate-400 bg-slate-900/80">
              <th className="p-3 w-9">
                <input
                  type="checkbox"
                  checked={allSelected}
                  onChange={toggleAll}
                  className="accent-emerald-500 cursor-pointer"
                />
              </th>
              <th className="p-3">Tên máy / Thư mục</th>
              <th className="p-3">Thiết bị & OS</th>
              <th className="p-3">Vùng / SIM / GPS</th>
              <th className="p-3">Proxy</th>
              <th className="p-3">Trạng thái</th>
              <th className="p-3 text-right">Thao tác</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/60 text-xs">
            {filtered.length === 0 ? (
              <tr>
                <td colSpan={7} className="p-10 text-center text-slate-500">
                  Không có máy nào phù hợp. Bấm "Thêm điện thoại" hoặc "+ Gắn" thiết bị ADB phía trên.
                </td>
              </tr>
            ) : (
              filtered.map((p) => {
                const checked = selectedIds.includes(p.id);
                let parsedTags = [];
                try {
                  parsedTags = JSON.parse(p.tags || '[]');
                } catch {
                  parsedTags = [];
                }
                return (
                  <tr
                    key={p.id}
                    className={`hover:bg-slate-800/35 transition ${
                      checked ? 'bg-emerald-950/15' : ''
                    }`}
                  >
                    <td className="p-3">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleOne(p.id)}
                        className="accent-emerald-500 cursor-pointer"
                      />
                    </td>
                    <td className="p-3">
                      <div className="font-semibold text-white flex items-center gap-2">
                        {p.name}
                        {p.folder && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-800 text-slate-300">
                            {p.folder}
                          </span>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-1 mt-1">
                        {Array.isArray(parsedTags) &&
                          parsedTags.map((tg, i) => (
                            <span
                              key={i}
                              className="text-[10px] px-1.5 py-0.2 rounded bg-cyan-500/15 text-cyan-300"
                            >
                              #{tg}
                            </span>
                          ))}
                        {p.notes && (
                          <span className="text-[11px] text-slate-500 truncate max-w-[180px]">
                            {p.notes}
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="p-3">
                      <div className="text-slate-200 font-medium flex items-center gap-1.5">
                        {p.preset}
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300">
                          {p.arm_mode || 'ndk-arm64'}
                        </span>
                      </div>
                      <div className="text-[11px] font-mono text-slate-500">
                        {p.runtime.toUpperCase()} • {p.adb_serial || 'auto'} • {p.uptime_days || 18}d
                      </div>
                    </td>
                    <td className="p-3">
                      <div className="text-slate-200">
                        {p.country} • {p.carrier}
                      </div>
                      <div className="text-[11px] text-slate-500">
                        {p.timezone} ({p.gps_lat?.toFixed(2)}, {p.gps_lon?.toFixed(2)})
                      </div>
                    </td>
                    <td className="p-3">
                      {p.proxy ? (
                        <span className="font-mono text-[11px] text-cyan-300">{p.proxy}</span>
                      ) : (
                        <span className="text-slate-500">Direct</span>
                      )}
                    </td>
                    <td className="p-3">
                      {p.state === 'booting' ? (
                        <div className="min-w-[148px] space-y-1">
                          <div className="flex items-center justify-between gap-2 text-[11px] font-semibold">
                            <span className="inline-flex items-center gap-1.5 text-emerald-300">
                              <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-ping" />
                              Đang mở
                            </span>
                            <span className="font-mono text-emerald-400">
                              {Math.max(1, Math.min(100, Number(p.boot_progress || 0)))}%
                            </span>
                          </div>
                          <div className="w-full h-1.5 rounded-full bg-slate-800 overflow-hidden border border-slate-700/70">
                            <div
                              className="h-full bg-emerald-500 transition-all duration-300"
                              style={{
                                width: `${Math.max(4, Math.min(100, Number(p.boot_progress || 4)))}%`,
                              }}
                            />
                          </div>
                          {p.boot_stage && (
                            <div
                              className="text-[10px] text-slate-400 truncate max-w-[175px]"
                              title={p.boot_stage}
                            >
                              {p.boot_stage}
                            </div>
                          )}
                        </div>
                      ) : (
                        <span
                          className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[11px] font-medium ${
                            p.state === 'running'
                              ? 'bg-emerald-500/20 text-emerald-400 border border-emerald-500/30'
                              : 'bg-slate-800 text-slate-400'
                          }`}
                        >
                          <span
                            className={`w-1.5 h-1.5 rounded-full ${
                              p.state === 'running'
                                ? 'bg-emerald-400 animate-pulse'
                                : 'bg-slate-500'
                            }`}
                          />
                          {p.state === 'running' ? 'Đang chạy' : 'Đã dừng'}
                        </span>
                      )}
                    </td>
                    <td className="p-3">
                      <div className="flex items-center justify-end gap-1.5">
                        <button
                          onClick={() => onTogglePhone(p)}
                          disabled={busyId === p.id}
                          className={`px-2.5 py-1 rounded-md font-medium flex items-center gap-1 ${
                            p.state === 'running' || p.state === 'booting'
                              ? 'bg-amber-600/20 hover:bg-amber-600/35 text-amber-300'
                              : 'bg-emerald-600/20 hover:bg-emerald-600/35 text-emerald-300'
                          }`}
                        >
                          {p.state === 'running' || p.state === 'booting' ? (
                            <Square className="w-3 h-3" />
                          ) : (
                            <Play className="w-3 h-3" />
                          )}
                          {p.state === 'running' || p.state === 'booting' ? 'Dừng' : 'Mở'}
                        </button>
                        <button
                          onClick={() => onOpenScreen(p)}
                          className="px-2 py-1 rounded-md bg-cyan-600/20 hover:bg-cyan-600/35 text-cyan-300 font-medium flex items-center gap-1"
                          title="Mở cửa sổ màn hình máy ảo (scrcpy)"
                        >
                          <Monitor className="w-3.5 h-3.5" />
                          <span>Màn hình</span>
                        </button>
                        <button
                          onClick={() => onOpenControl(p)}
                          className="p-1.5 rounded-md bg-slate-800 hover:bg-slate-700 text-slate-200"
                          title="Điều khiển trực tiếp"
                        >
                          <Sliders className="w-3.5 h-3.5" />
                        </button>
                        <button
                          onClick={() => onOpenEdit(p)}
                          className="p-1.5 rounded-md bg-slate-800 hover:bg-slate-700 text-slate-200"
                          title="Cài đặt điện thoại (6 tab)"
                        >
                          <Settings className="w-3.5 h-3.5" />
                        </button>
                        <button
                          onClick={() => onDeletePhone(p)}
                          className="p-1.5 rounded-md bg-red-950/50 hover:bg-red-900/60 text-red-300"
                          title="Xóa máy"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
