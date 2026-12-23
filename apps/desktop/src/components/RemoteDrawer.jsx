import { useRef, useState } from 'react';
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
  Hand,
  ArrowUp,
  ArrowDown,
  ZoomIn,
  ZoomOut,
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
  humanMode,
  setHumanMode,
  onClose,
  onRefresh,
  onTapPixel,
  onSwipePixels,
  onLongPressPixel,
  onPinchPixels,
  onSendKey,
  onSendText,
  onOpenUrl,
  onInstallApk,
  onNewIdentity,
}) {
  const imgRef = useRef(null);
  const dragStartRef = useRef(null);
  const [dragTrail, setDragTrail] = useState(null);

  if (!activePhone) return null;

  const toDeviceCoords = (clientX, clientY) => {
    const rect = imgRef.current.getBoundingClientRect();
    const natW = imgRef.current.naturalWidth || 1220;
    const natH = imgRef.current.naturalHeight || 2712;
    const x = Math.round(((clientX - rect.left) / rect.width) * natW);
    const y = Math.round(((clientY - rect.top) / rect.height) * natH);
    return {
      x: Math.max(0, Math.min(natW, x)),
      y: Math.max(0, Math.min(natH, y)),
      relX: clientX - rect.left,
      relY: clientY - rect.top,
      natW,
      natH,
    };
  };

  const handlePointerDown = (e) => {
    if (!imgRef.current) return;
    e.preventDefault();
    const pt = toDeviceCoords(e.clientX, e.clientY);
    dragStartRef.current = { ...pt, time: Date.now() };
    setDragTrail({ x1: pt.relX, y1: pt.relY, x2: pt.relX, y2: pt.relY });
  };

  const handlePointerMove = (e) => {
    if (!dragStartRef.current || !imgRef.current) return;
    const pt = toDeviceCoords(e.clientX, e.clientY);
    setDragTrail({
      x1: dragStartRef.current.relX,
      y1: dragStartRef.current.relY,
      x2: pt.relX,
      y2: pt.relY,
    });
  };

  const handlePointerUp = (e) => {
    if (!dragStartRef.current || !imgRef.current) return;
    const start = dragStartRef.current;
    dragStartRef.current = null;
    setDragTrail(null);

    const end = toDeviceCoords(e.clientX, e.clientY);
    const dist = Math.hypot(end.relX - start.relX, end.relY - start.relY);
    const elapsed = Date.now() - start.time;

    if (dist >= 14 && onSwipePixels) {
      const dur = Math.max(160, Math.min(1800, elapsed || 340));
      onSwipePixels(start.x, start.y, end.x, end.y, dur);
    } else if (elapsed >= 450 && onLongPressPixel) {
      onLongPressPixel(start.x, start.y, Math.min(2500, elapsed));
    } else {
      onTapPixel(start.x, start.y);
    }
  };

  const natW = imgRef.current?.naturalWidth || 1220;
  const natH = imgRef.current?.naturalHeight || 2712;

  return (
    <aside className="w-[380px] shrink-0 border-l border-slate-800 bg-slate-900/95 p-4 flex flex-col gap-3 overflow-y-auto">
      <div className="flex items-center justify-between border-b border-slate-800 pb-3">
        <div>
          <div className="font-semibold text-sm text-white">{activePhone.name}</div>
          <div className="text-[11px] text-slate-400 font-mono">{activePhone.adb_serial}</div>
        </div>
        <button onClick={onClose} className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400">
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Human Touch Mode Toggle */}
      <label className="flex items-center justify-between px-3 py-2 rounded-xl border border-emerald-500/25 bg-emerald-950/20 text-[11px] cursor-pointer">
        <span className="flex items-center gap-2 text-emerald-300 font-medium">
          <Hand className="w-3.5 h-3.5" />
          Cảm ứng người thật (evdev MT • Bezier)
        </span>
        <input
          type="checkbox"
          checked={humanMode}
          onChange={(e) => setHumanMode(e.target.checked)}
          className="accent-emerald-500"
        />
      </label>

      <div className="rounded-xl border border-slate-800 bg-slate-950 p-2 flex flex-col items-center">
        {screenshot ? (
          <div className="relative inline-block select-none">
            <img
              ref={imgRef}
              src={screenshot}
              alt="Phone Screen"
              draggable={false}
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={handlePointerUp}
              onPointerLeave={() => {
                dragStartRef.current = null;
                setDragTrail(null);
              }}
              className="max-h-[340px] rounded-lg cursor-crosshair select-none touch-none"
              title="Chạm = Tap | Giữ lâu = Long Press | Kéo thả = Vuốt cong Bezier"
            />
            {dragTrail && (
              <svg className="pointer-events-none absolute inset-0 w-full h-full">
                <line
                  x1={dragTrail.x1}
                  y1={dragTrail.y1}
                  x2={dragTrail.x2}
                  y2={dragTrail.y2}
                  stroke="#34d399"
                  strokeWidth="2.5"
                  strokeDasharray="4 2"
                />
                <circle cx={dragTrail.x1} cy={dragTrail.y1} r="5" fill="#10b981" />
                <circle cx={dragTrail.x2} cy={dragTrail.y2} r="5" fill="#22d3ee" />
              </svg>
            )}
          </div>
        ) : (
          <div className="h-44 flex items-center justify-center text-xs text-slate-500 text-center px-4">
            Bấm "Chụp màn hình" khi máy đã khởi động xong. Hỗ trợ Chạm, Giữ lâu và Kéo thả để vuốt cong Bezier.
          </div>
        )}

        {/* Quick Human Gesture Strip */}
        <div className="grid grid-cols-4 gap-1.5 w-full mt-2 text-[11px]">
          <button
            onClick={() =>
              onSwipePixels?.(
                Math.round(natW * 0.5),
                Math.round(natH * 0.76),
                Math.round(natW * 0.5),
                Math.round(natH * 0.24),
                340
              )
            }
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-slate-800/90 hover:bg-slate-700 text-emerald-300"
            title="Vuốt lên tự nhiên (lướt Feed/TikTok)"
          >
            <ArrowUp className="w-3 h-3" /> Lướt
          </button>
          <button
            onClick={() =>
              onSwipePixels?.(
                Math.round(natW * 0.5),
                Math.round(natH * 0.28),
                Math.round(natW * 0.5),
                Math.round(natH * 0.75),
                360
              )
            }
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-slate-800/90 hover:bg-slate-700 text-slate-200"
            title="Vuốt xuống"
          >
            <ArrowDown className="w-3 h-3" /> Xuống
          </button>
          <button
            onClick={() =>
              onPinchPixels?.(Math.round(natW * 0.5), Math.round(natH * 0.5), 140, 480, 420)
            }
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-slate-800/90 hover:bg-slate-700 text-cyan-300"
            title="Phóng to 2 ngón (Pinch Out)"
          >
            <ZoomIn className="w-3 h-3" /> Phóng
          </button>
          <button
            onClick={() =>
              onPinchPixels?.(Math.round(natW * 0.5), Math.round(natH * 0.5), 480, 140, 420)
            }
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-slate-800/90 hover:bg-slate-700 text-cyan-300"
            title="Thu nhỏ 2 ngón (Pinch In)"
          >
            <ZoomOut className="w-3 h-3" /> Thu
          </button>
        </div>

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
          placeholder={humanMode ? 'Gõ chữ nhịp người thật (~8 ký tự/s)...' : 'Gõ chữ nhanh vào máy...'}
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
