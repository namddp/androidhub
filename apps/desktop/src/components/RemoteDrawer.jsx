import { useRef } from 'react';
import {
  X,
  Camera,
  ArrowLeft,
  Home,
  Layers,
  Download,
  Fingerprint,
  Send,
  Link as LinkIcon,
} from 'lucide-react';

export default function RemoteDrawer({
  activePhone,
  screenshot,
  deviceInfo,
  identityInfo,
  inputText,
  setInputText,
  inputUrl,
  setInputUrl,
  busyId,
  onClose,
  onRefresh,
  onTapPixel,
  onSendKey,
  onSendText,
  onOpenUrl,
  onInstallApk,
  onNewIdentity,
}) {
  const imgRef = useRef(null);

  if (!activePhone) return null;

  const handleClickImage = (e) => {
    if (!imgRef.current) return;
    const rect = imgRef.current.getBoundingClientRect();
    const natW = imgRef.current.naturalWidth || 1080;
    const natH = imgRef.current.naturalHeight || 2400;
    const x = Math.round(((e.clientX - rect.left) / rect.width) * natW);
    const y = Math.round(((e.clientY - rect.top) / rect.height) * natH);
    onTapPixel(x, y);
  };

  return (
    <aside className="w-[370px] shrink-0 border-l border-slate-800 bg-slate-900/95 p-4 flex flex-col gap-3 overflow-y-auto">
      <div className="flex items-center justify-between border-b border-slate-800 pb-3">
        <div>
          <div className="font-semibold text-sm text-white">{activePhone.name}</div>
          <div className="text-[11px] text-slate-400 font-mono">{activePhone.adb_serial}</div>
        </div>
        <button onClick={onClose} className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400">
          <X className="w-4 h-4" />
        </button>
      </div>

      <div className="rounded-xl border border-slate-800 bg-slate-950 p-2 flex flex-col items-center">
        {screenshot ? (
          <img
            ref={imgRef}
            src={screenshot}
            alt="Phone Screen"
            onClick={handleClickImage}
            className="max-h-[340px] rounded-lg cursor-crosshair select-none"
            title="Bấm trực tiếp lên ảnh để chạm (Tap)"
          />
        ) : (
          <div className="h-44 flex items-center justify-center text-xs text-slate-500 text-center px-4">
            Bấm "Chụp màn hình" khi máy đã khởi động xong để xem & chạm trực tiếp.
          </div>
        )}
        <div className="flex items-center gap-2 w-full mt-2">
          <button
            onClick={() => onRefresh(activePhone.id)}
            disabled={busyId === 'control-refresh'}
            className="flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs"
          >
            <Camera className="w-3.5 h-3.5 text-emerald-400" />
            {busyId === 'control-refresh' ? 'Đang tải...' : 'Chụp màn hình'}
          </button>
          <button onClick={() => onSendKey('back')} className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700" title="Back">
            <ArrowLeft className="w-3.5 h-3.5" />
          </button>
          <button onClick={() => onSendKey('home')} className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700" title="Home">
            <Home className="w-3.5 h-3.5" />
          </button>
          <button onClick={() => onSendKey('recents')} className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700" title="Recents">
            <Layers className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {deviceInfo && (
        <div className="p-3 rounded-xl border border-slate-800 bg-slate-950/70 text-[11px] space-y-1 text-slate-300">
          <div><span className="text-slate-500">Model:</span> {deviceInfo.manufacturer} {deviceInfo.model}</div>
          <div><span className="text-slate-500">Android:</span> {deviceInfo.android_version} (SDK {deviceInfo.sdk})</div>
          <div><span className="text-slate-500">Màn hình:</span> {deviceInfo.resolution} • Pin: {deviceInfo.battery}%</div>
          <div className="truncate"><span className="text-slate-500">Uptime:</span> {deviceInfo.uptime}</div>
        </div>
      )}

      <div className="grid grid-cols-2 gap-2">
        <button
          onClick={onInstallApk}
          disabled={busyId === 'apk'}
          className="flex items-center justify-center gap-1.5 py-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium"
        >
          <Download className="w-3.5 h-3.5 text-cyan-400" />
          {busyId === 'apk' ? 'Đang cài...' : 'Cài file APK'}
        </button>
        <button
          onClick={onNewIdentity}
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

      <form onSubmit={onSendText} className="flex gap-1.5">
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

      <form onSubmit={onOpenUrl} className="flex gap-1.5">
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
  );
}
