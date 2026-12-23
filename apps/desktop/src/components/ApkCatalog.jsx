import { Plus, Trash2, Download, Package } from 'lucide-react';

export default function ApkCatalog({
  apps,
  selectedPhoneIds,
  busyId,
  onAddApk,
  onDeleteApk,
  onInstallMany,
}) {
  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold text-white">Kho ứng dụng APK</h2>
          <p className="text-xs text-slate-400">
            Lưu sẵn file `.apk` (TikTok, Facebook, Chrome, Zalo...) để cài hàng loạt lên nhiều máy chỉ bằng 1 click
          </p>
        </div>
        <button
          onClick={onAddApk}
          className="flex items-center gap-2 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-semibold text-white"
        >
          <Plus className="w-4 h-4" /> Thêm APK từ máy tính
        </button>
      </div>

      {apps.length === 0 ? (
        <div className="p-10 text-center rounded-xl border border-dashed border-slate-800 text-slate-400 text-sm">
          Kho APK đang trống. Bấm "Thêm APK từ máy tính" để đưa file `.apk` vào kho.
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
          {apps.map((app) => (
            <div
              key={app.id}
              className="p-4 rounded-xl border border-slate-800 bg-slate-900/60 flex flex-col justify-between gap-3"
            >
              <div className="flex items-start gap-3">
                <div className="w-9 h-9 rounded-lg bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center text-emerald-400 shrink-0">
                  <Package className="w-4 h-4" />
                </div>
                <div className="min-w-0">
                  <div className="font-semibold text-white text-sm truncate">{app.name}</div>
                  <div className="text-xs text-slate-400">
                    {(app.size_bytes / (1024 * 1024)).toFixed(2)} MB
                  </div>
                </div>
              </div>
              <div className="flex gap-2">
                <button
                  onClick={() => onInstallMany(app.id, selectedPhoneIds)}
                  disabled={busyId === app.id || selectedPhoneIds.length === 0}
                  className="flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 disabled:opacity-40 text-emerald-300 text-xs font-medium"
                >
                  <Download className="w-3.5 h-3.5" />
                  {selectedPhoneIds.length > 0
                    ? `Cài lên ${selectedPhoneIds.length} máy đã chọn`
                    : 'Tick chọn máy để cài'}
                </button>
                <button
                  onClick={() => onDeleteApk(app.id)}
                  className="p-2 rounded-lg bg-red-950/50 hover:bg-red-900/60 text-red-300"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
