import 'package:flutter/material.dart';

// A connection always has a visible local control. The presenter never changes
// authorization; that decision stays in ServerModel and the existing CM.
const asopoBarSize = Size(356, 58);
const asopoAskSize = Size(374, 202);

enum AsopoNoticeMode { idle, request, active, details }

bool asopoNeedsAttention({required bool incomingCall, required bool inCall,
  required bool fromSwitch}) => incomingCall || inCall || fromSwitch;

AsopoNoticeMode asopoNoticeMode({
  required int live,
  required int waiting,
  required bool desktopRequest,
  required bool details,
  required bool attention,
}) {
  if (live == 0) return AsopoNoticeMode.idle;
  if (details || attention) return AsopoNoticeMode.details;
  if (waiting == 0) return AsopoNoticeMode.active;
  // In mixed, concurrent or non-desktop requests show the full original
  // controls, never a generic Accept which might target another connection.
  return live == 1 && desktopRequest
      ? AsopoNoticeMode.request
      : AsopoNoticeMode.details;
}

class AsopoNotice extends StatelessWidget {
  const AsopoNotice({super.key, required this.mode, required this.onMove,
    required this.onDetails, required this.onStop, this.onAllow,
    this.label = 'Asistencia en curso', this.peer = '', this.count = 1,
    this.ended = false});
  final AsopoNoticeMode mode;
  final VoidCallback onMove, onDetails, onStop;
  final VoidCallback? onAllow;
  final String label, peer;
  final int count;
  final bool ended;

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final fg = dark ? const Color(0xfff4f7fc) : const Color(0xff172c3a);
    final muted = dark ? const Color(0xffbecbd6) : const Color(0xff455d70);
    final bg = dark ? const Color(0xff18252e) : Colors.white;
    final green = dark ? const Color(0xff64e6c1) : const Color(0xff00684f);
    final red = dark ? const Color(0xffffb6ac) : const Color(0xffa32d2d);
    final request = mode == AsopoNoticeMode.request;
    final idle = mode == AsopoNoticeMode.idle;
    final size = request ? asopoAskSize : asopoBarSize;
    final title = idle ? (ended ? 'Asistencia finalizada' : 'Preparando asistencia…')
        : request ? 'Solicitud de acceso' : count > 1 ? '$count sesiones' : label;
    Widget button(String text, VoidCallback? tap, Color ink, Color fill, {IconData? icon}) =>
      Material(color: fill, borderRadius: BorderRadius.circular(9),
        child: InkWell(onTap: tap, borderRadius: BorderRadius.circular(9),
          child: Container(height: 36, padding: const EdgeInsets.symmetric(horizontal: 11),
            child: FittedBox(fit: BoxFit.scaleDown, child: Row(mainAxisAlignment: MainAxisAlignment.center, mainAxisSize: MainAxisSize.min,
              children: [if (icon != null) ...[Icon(icon, color: ink, size: 16), const SizedBox(width: 5)],
                Text(text, style: TextStyle(fontWeight: FontWeight.w600, color: ink, fontSize: 13))])))));
    final header = Row(children: [
      Tooltip(message: 'Arrastra para mover', child: MouseRegion(cursor: SystemMouseCursors.move,
        child: GestureDetector(behavior: HitTestBehavior.opaque, onPanStart: (_) => onMove(),
          child: SizedBox(width: 30, height: 44, child: Icon(Icons.drag_indicator_rounded, size: 19, color: muted))))),
      Expanded(child: Tooltip(message: idle ? 'Asopo' : 'Ver detalles y permisos',
        child: InkWell(borderRadius: BorderRadius.circular(7), onTap: idle ? null : onDetails,
          child: Row(children: [
            Icon(request ? Icons.shield_outlined : idle ? Icons.desktop_windows_rounded : Icons.screen_share_outlined,
              color: idle ? muted : green, size: 22),
            const SizedBox(width: 9),
            Expanded(child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text('Asopo', maxLines: 1, overflow: TextOverflow.ellipsis, style: TextStyle(fontSize: 12, color: green, fontWeight: FontWeight.w700)),
              Text(title, maxLines: 1, overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 14, color: fg, fontWeight: FontWeight.w600)),
            ])),
            if (!idle && !request) Icon(Icons.expand_more_rounded, size: 17, color: muted),
          ])))),
      const SizedBox(width: 6),
      if (request) TextButton(onPressed: onDetails, child: Text('Permisos', style: TextStyle(color: green, fontSize: 13)))
      else if (!idle || ended) button(idle ? 'Cerrar' : count > 1 ? 'Desconectar todo' : 'Desconectar', onStop, red,
          dark ? const Color(0xff482d31) : const Color(0xffffedeb), icon: count > 1 ? null : Icons.close_rounded),
      const SizedBox(width: 9),
    ]);
    return ColoredBox(color: bg, child: Center(child: FittedBox(fit: BoxFit.scaleDown,
      child: SizedBox(width: size.width - 6,
        child: Material(color: bg, child: Column(mainAxisSize: MainAxisSize.min, children: [
          header,
          if (request) Padding(padding: const EdgeInsets.fromLTRB(17, 7, 17, 4), child: Column(
            crossAxisAlignment: CrossAxisAlignment.start, children: [
            Text('¿Permites que el equipo de Asopo vea y controle tu pantalla?',
              style: TextStyle(fontSize: 16, height: 1.24, fontWeight: FontWeight.w600, color: fg)),
            const SizedBox(height: 7),
            Text('Origen: $peer', maxLines: 1, overflow: TextOverflow.ellipsis, style: TextStyle(color: muted, fontSize: 12)),
            Text('Acepta solo si esperabas esta asistencia.', style: TextStyle(color: muted, fontSize: 12)),
            const SizedBox(height: 12),
            Row(children: [Expanded(child: button('Cancelar', onStop, fg, dark ? const Color(0xff344450) : const Color(0xffedf2f5))),
              const SizedBox(width: 10),
              if (onAllow != null) Expanded(child: button('Aceptar', onAllow, Colors.white, const Color(0xff00684f))),
            ])
          ])),
        ]))))));
  }
}
