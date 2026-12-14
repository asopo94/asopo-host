// Asopo: componentes visuales corporativos compartidos por Asopo Host y Asopo Soporte.
// Derivado de RustDesk (AGPL-3.0); modificaciones de Informatica Asopo, 2026-12-05.
// Widgets puros: sin FFI ni modelos, para poder probarlos y dibujarlos de forma aislada.
import 'package:flutter/material.dart';

class AsopoBrand {
  static const Color navy = Color(0xFF0E2240);
  static const Color navySoft = Color(0xFF17365F);
  static const Color steel = Color(0xFF7890B0);
  static const Color green = Color(0xFF44A22A);
  static const Color blue = Color(0xFF009DE0);
  static const Color amber = Color(0xFFF7AA06);
  static const Color red = Color(0xFFE3001B);
}

/// Marca de Informatica Asopo (cuatro teclas), dibujada con las mismas medidas que el icono.
class AsopoMark extends StatelessWidget {
  final double size;
  final bool border;
  const AsopoMark({Key? key, this.size = 32, this.border = true})
      : super(key: key);

  @override
  Widget build(BuildContext context) => CustomPaint(
      size: Size.square(size), painter: _AsopoMarkPainter(border));
}

class _AsopoMarkPainter extends CustomPainter {
  final bool border;
  _AsopoMarkPainter(this.border);

  @override
  void paint(Canvas canvas, Size size) {
    final s = size.width / 1024;
    RRect box(double x, double y, double w, double h, double r) =>
        RRect.fromRectAndRadius(
            Rect.fromLTWH(x * s, y * s, w * s, h * s), Radius.circular(r * s));
    final p = Paint()..isAntiAlias = true;
    if (border) {
      p.color = AsopoBrand.steel;
      canvas.drawRRect(box(0, 0, 1024, 1024, 215), p);
    }
    p.color = AsopoBrand.navy;
    canvas.drawRRect(box(31, 31, 962, 962, 184), p);
    p.color = AsopoBrand.green;
    canvas.drawRRect(box(159, 159, 317, 317, 76), p);
    p.color = AsopoBrand.blue;
    canvas.drawCircle(Offset(706.5 * s, 317.5 * s), 158.5 * s, p);
    p.color = AsopoBrand.amber;
    canvas.drawRRect(box(159, 548, 317, 317, 76), p);
    p.color = AsopoBrand.red;
    canvas.drawRRect(box(548, 548, 317, 317, 76), p);
  }

  @override
  bool shouldRepaint(covariant _AsopoMarkPainter old) => old.border != border;
}

class AsopoColorStrip extends StatelessWidget {
  final double height;
  const AsopoColorStrip({Key? key, this.height = 3}) : super(key: key);

  @override
  Widget build(BuildContext context) => SizedBox(
      height: height,
      child: Row(children: const [
        Expanded(child: ColoredBox(color: AsopoBrand.green)),
        Expanded(child: ColoredBox(color: AsopoBrand.blue)),
        Expanded(child: ColoredBox(color: AsopoBrand.amber)),
        Expanded(child: ColoredBox(color: AsopoBrand.red)),
      ]));
}

class AsopoHeader extends StatelessWidget {
  final String title;
  final String subtitle;
  final double markSize;
  final List<Widget> actions;
  final EdgeInsets padding;
  const AsopoHeader(
      {Key? key,
      required this.title,
      this.subtitle = '',
      this.markSize = 40,
      this.actions = const [],
      this.padding = const EdgeInsets.fromLTRB(18, 16, 14, 16)})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    final big = markSize >= 36;
    return Column(mainAxisSize: MainAxisSize.min, children: [
      Container(
        color: AsopoBrand.navy,
        padding: padding,
        child: Row(children: [
          AsopoMark(size: markSize),
          SizedBox(width: big ? 14 : 9),
          Expanded(
              child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                Text(title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                        color: Colors.white,
                        fontSize: big ? 21 : 14.5,
                        fontWeight: FontWeight.w600)),
                if (subtitle.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: Text(subtitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                            color: Color(0xFFB9C7DB), fontSize: 12.5)),
                  ),
              ])),
          ...actions,
        ]),
      ),
      const AsopoColorStrip(),
    ]);
  }
}

/// Pantalla principal de Asopo Host.
class AsopoHostView extends StatelessWidget {
  final String id;
  final bool? provisioned; // null: comprobando
  final String version;
  final VoidCallback onProvision;
  final VoidCallback onRefresh;
  final VoidCallback onCopyId;
  // Asopo 20261214 (orden de Alfonso): «Solicitar ayuda» abre un caso de servicio, como en TeamViewer.
  final Map<String, dynamic>? helpCase;
  final bool helpBusy;
  final VoidCallback? onHelp;
  final VoidCallback? onCancelHelp;
  const AsopoHostView(
      {Key? key,
      required this.id,
      required this.provisioned,
      this.helpCase,
      this.helpBusy = false,
      this.onHelp,
      this.onCancelHelp,
      required this.onProvision,
      required this.onRefresh,
      required this.onCopyId,
      this.version = ''})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final fg = dark ? Colors.white : AsopoBrand.navy;
    final muted = dark ? const Color(0xFFAEBBD0) : const Color(0xFF5B6B82);
    final cardBg = dark ? const Color(0xFF1B2A44) : const Color(0xFFF3F6FA);
    final line = dark ? const Color(0xFF2C4166) : const Color(0xFFD5DEEA);
    final ready = provisioned == true;
    final statusColor = provisioned == null
        ? AsopoBrand.steel
        : (ready ? AsopoBrand.green : AsopoBrand.amber);
    final statusIcon = provisioned == null
        ? Icons.hourglass_empty_rounded
        : (ready ? Icons.verified_user_rounded : Icons.lock_outline_rounded);
    final statusText = provisioned == null
        ? 'Comprobando el estado del equipo…'
        : (ready
            ? 'Equipo protegido. Se accede con la contraseña propia de este equipo o, sin ella, solo si usted lo acepta en esta pantalla.'
            : 'Acceso sin configurar. Un técnico solo puede conectarse si usted lo acepta en esta pantalla.');
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      const AsopoHeader(
          title: 'Asopo Host',
          subtitle: 'Asistencia remota · Informática Asopo',
          markSize: 42),
      Expanded(
          child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
        child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
          Text('ID DE ESTE EQUIPO',
              style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  letterSpacing: 1.1,
                  color: muted)),
          const SizedBox(height: 6),
          Container(
            padding: const EdgeInsets.fromLTRB(16, 8, 6, 8),
            decoration: BoxDecoration(
                color: cardBg,
                borderRadius: BorderRadius.circular(10),
                border: Border.all(color: line)),
            child: Row(children: [
              Expanded(
                  child: FittedBox(
                      fit: BoxFit.scaleDown,
                      alignment: Alignment.centerLeft,
                      child: Text(id.isEmpty ? '···' : id,
                          maxLines: 1,
                          style: TextStyle(
                              fontSize: 30,
                              fontWeight: FontWeight.w600,
                              letterSpacing: 1.5,
                              color: fg)))),
              IconButton(
                  tooltip: 'Copiar ID',
                  onPressed: id.isEmpty ? null : onCopyId,
                  icon: Icon(Icons.copy_rounded, size: 20, color: muted)),
            ]),
          ),
          const SizedBox(height: 8),
          Text(
              'Indique este número al técnico de Informática Asopo cuando solicite asistencia.',
              style: TextStyle(fontSize: 12.5, color: muted, height: 1.35)),
          const SizedBox(height: 16),
          AsopoHelpBlock(helpCase: helpCase, busy: helpBusy, onHelp: onHelp, onCancel: onCancelHelp),
          const SizedBox(height: 16),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
                color: statusColor.withOpacity(dark ? 0.18 : 0.10),
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: statusColor.withOpacity(0.55))),
            child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Icon(statusIcon, size: 18, color: statusColor),
              const SizedBox(width: 10),
              Expanded(
                  child: Text(statusText,
                      style:
                          TextStyle(fontSize: 12.5, color: fg, height: 1.35))),
            ]),
          ),
          const SizedBox(height: 16),
          SizedBox(
              width: double.infinity,
              height: 40,
              child: ElevatedButton(
                  style: ElevatedButton.styleFrom(
                      backgroundColor: dark ? AsopoBrand.blue : AsopoBrand.navy,
                      foregroundColor: Colors.white,
                      elevation: 0,
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(8))),
                  onPressed: onProvision,
                  child: Text(ready
                      ? 'Renovar contraseña de acceso'
                      : 'Configurar acceso'))),
          Center(
              child: TextButton(
                  onPressed: onRefresh,
                  child: Text('Actualizar estado',
                      style: TextStyle(
                          fontSize: 12.5,
                          color:
                              dark ? AsopoBrand.blue : AsopoBrand.navySoft)))),
        ]),
      )),
      Container(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 10),
        decoration: BoxDecoration(border: Border(top: BorderSide(color: line))),
        child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
          Row(children: [
            Text('© Informática Asopo',
                style: TextStyle(
                    fontSize: 12, fontWeight: FontWeight.w600, color: fg)),
            const Spacer(),
            if (version.isNotEmpty)
              Text('v' + version, style: TextStyle(fontSize: 11, color: muted)),
          ]),
          const SizedBox(height: 2),
          Text('Todos los derechos reservados.',
              style: TextStyle(fontSize: 10.5, color: muted, height: 1.3)),
        ]),
      ),
    ]);
  }
}

/// Asopo 20261214 (orden de Alfonso): «Solicitar ayuda» en la ventana del Host. Sin caso abierto, botón;
/// con caso abierto, su estado y la explicación de que el técnico pedirá permiso en esta pantalla.
class AsopoHelpBlock extends StatelessWidget {
  final Map<String, dynamic>? helpCase;
  final bool busy;
  final VoidCallback? onHelp;
  final VoidCallback? onCancel;
  const AsopoHelpBlock(
      {Key? key, this.helpCase, this.busy = false, this.onHelp, this.onCancel})
      : super(key: key);

  static bool isOpen(Map<String, dynamic>? c) {
    final st = (c?['state'] ?? '').toString();
    return st == 'abierto' || st == 'atendiendo';
  }

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final fg = dark ? Colors.white : AsopoBrand.navy;
    final muted = dark ? const Color(0xFFAEBBD0) : const Color(0xFF5B6B82);
    final c = helpCase;
    final st = (c?['state'] ?? '').toString();
    final num = (c?['num'] ?? '').toString();
    final tech = (c?['tech'] ?? '').toString();
    if (!isOpen(c)) {
      final ended = {
        'cerrado': 'cerrado por el técnico',
        'cancelado': 'cancelado',
        'caducado': 'caducado'
      }[st];
      return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        SizedBox(
            height: 44,
            child: ElevatedButton.icon(
                style: ElevatedButton.styleFrom(
                    backgroundColor: AsopoBrand.green,
                    foregroundColor: Colors.white,
                    elevation: 0,
                    shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(8))),
                onPressed: busy ? null : onHelp,
                icon: const Icon(Icons.support_agent_rounded, size: 20),
                label: const Text('Solicitar ayuda',
                    style:
                        TextStyle(fontSize: 15, fontWeight: FontWeight.w600)))),
        if (ended != null && num.isNotEmpty)
          Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text('Caso nº $num $ended.',
                  style: TextStyle(fontSize: 12, color: muted))),
      ]);
    }
    final color = st == 'atendiendo' ? AsopoBrand.green : AsopoBrand.blue;
    const tail =
        ' Cuando vaya a conectarse aparecerá una ventana en esta pantalla: pulse «Aceptar» para permitir el acceso.';
    final text = st == 'atendiendo'
        ? (tech.isEmpty
                ? 'Un técnico está atendiendo su solicitud.'
                : 'Le está atendiendo $tech.') +
            tail
        : 'Un técnico de Informática Asopo la atenderá en breve.' + tail;
    return Container(
      padding: const EdgeInsets.fromLTRB(12, 10, 6, 2),
      decoration: BoxDecoration(
          color: color.withOpacity(dark ? 0.18 : 0.10),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(color: color.withOpacity(0.55))),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Row(children: [
          Icon(Icons.support_agent_rounded, size: 18, color: color),
          const SizedBox(width: 8),
          Expanded(
              child: Text('Solicitud de ayuda enviada · caso nº $num',
                  style: TextStyle(
                      fontSize: 13, fontWeight: FontWeight.w700, color: fg))),
        ]),
        const SizedBox(height: 6),
        Padding(
            padding: const EdgeInsets.only(right: 6),
            child: Text(text,
                style: TextStyle(fontSize: 12.5, color: fg, height: 1.35))),
        Align(
            alignment: Alignment.centerRight,
            child: TextButton(
                onPressed: busy ? null : onCancel,
                child: Text('Cancelar solicitud',
                    style: TextStyle(
                        fontSize: 12.5,
                        color: dark ? AsopoBrand.blue : AsopoBrand.navySoft)))),
      ]),
    );
  }
}

class AsopoPeerItem {
  final String id;
  final String name;
  final String detail;
  final bool online;
  const AsopoPeerItem(
      {required this.id,
      required this.name,
      this.detail = '',
      this.online = false});
}

class AsopoGroupItem {
  final String? tag; // null: equipos sin grupo
  final String name;
  final Color? color;
  final List<AsopoPeerItem> peers;
  const AsopoGroupItem(
      {required this.tag, required this.name, required this.peers, this.color});
}

/// Barra lateral de Asopo Soporte: equipos de la libreta ordenados por grupos.
class AsopoGroupsView extends StatefulWidget {
  final bool loggedIn;
  final bool loading;
  final bool canEdit;
  final String userName;
  final String error;
  final List<AsopoGroupItem> groups;
  final VoidCallback onLogin;
  final VoidCallback onRefresh;
  final VoidCallback onAddGroup;
  final VoidCallback onAddPeer;
  final void Function(AsopoPeerItem peer) onConnect;
  final void Function(AsopoPeerItem peer, Offset position) onPeerMenu;
  final void Function(AsopoGroupItem group, Offset position) onGroupMenu;
  final Widget? footerLeading;
  const AsopoGroupsView(
      {Key? key,
      required this.loggedIn,
      required this.groups,
      required this.onLogin,
      required this.onRefresh,
      required this.onAddGroup,
      required this.onAddPeer,
      required this.onConnect,
      required this.onPeerMenu,
      required this.onGroupMenu,
      this.loading = false,
      this.canEdit = true,
      this.userName = '',
      this.error = '',
      this.footerLeading})
      : super(key: key);

  @override
  State<AsopoGroupsView> createState() => _AsopoGroupsViewState();
}

class _AsopoGroupsViewState extends State<AsopoGroupsView> {
  final _collapsed = <String>{};
  final _search = TextEditingController();
  String _filter = '';
  String? _selected;

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  bool _match(AsopoPeerItem p) =>
      _filter.isEmpty ||
      p.name.toLowerCase().contains(_filter) ||
      p.id.contains(_filter.replaceAll(' ', '')) ||
      p.detail.toLowerCase().contains(_filter);

  Widget _headerButton(IconData icon, String tip, VoidCallback onPressed) =>
      Tooltip(
          message: tip,
          child: InkResponse(
              onTap: onPressed,
              radius: 15,
              child: Padding(
                  padding: const EdgeInsets.all(5),
                  child: Icon(icon, size: 18, color: const Color(0xFFD6DFEC)))));

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final dark = theme.brightness == Brightness.dark;
    final fg = dark ? Colors.white : AsopoBrand.navy;
    final muted = dark ? const Color(0xFFAEBBD0) : const Color(0xFF5B6B82);
    final line = dark ? const Color(0xFF2C4166) : const Color(0xFFD5DEEA);
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      AsopoHeader(
          title: 'Equipos',
          markSize: 24,
          padding: const EdgeInsets.fromLTRB(12, 9, 6, 9),
          actions: [
            if (widget.loggedIn)
              _headerButton(Icons.refresh_rounded, 'Actualizar', widget.onRefresh),
            if (widget.loggedIn && widget.canEdit)
              _headerButton(Icons.add_to_queue_rounded, 'Añadir equipo',
                  widget.onAddPeer),
            if (widget.loggedIn && widget.canEdit)
              _headerButton(Icons.create_new_folder_outlined, 'Nuevo grupo',
                  widget.onAddGroup),
          ]),
      SizedBox(
          height: 2,
          child: widget.loading
              ? const LinearProgressIndicator(
                  minHeight: 2, color: AsopoBrand.blue)
              : null),
      Expanded(
          child: widget.loggedIn
              ? _buildList(dark, fg, muted, line)
              : _buildLogin(dark, fg, muted)),
      Container(
        height: 34,
        padding: const EdgeInsets.only(left: 8, right: 10),
        decoration: BoxDecoration(border: Border(top: BorderSide(color: line))),
        child: Row(children: [
          if (widget.footerLeading != null) widget.footerLeading!,
          if (widget.footerLeading != null) const SizedBox(width: 8),
          Icon(Icons.person_outline_rounded, size: 15, color: muted),
          const SizedBox(width: 4),
          Expanded(
              child: Text(
                  widget.loggedIn && widget.userName.isNotEmpty
                      ? widget.userName
                      : 'Sin sesión',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(fontSize: 11.5, color: muted))),
        ]),
      ),
    ]);
  }

  Widget _buildLogin(bool dark, Color fg, Color muted) => Padding(
        padding: const EdgeInsets.all(18),
        child: Column(mainAxisAlignment: MainAxisAlignment.center, children: [
          Icon(Icons.lock_outline_rounded, size: 30, color: muted),
          const SizedBox(height: 10),
          Text('Inicie sesión para ver sus equipos y grupos.',
              textAlign: TextAlign.center,
              style: TextStyle(fontSize: 12.5, color: fg, height: 1.35)),
          const SizedBox(height: 14),
          ElevatedButton(
              style: ElevatedButton.styleFrom(
                  backgroundColor: dark ? AsopoBrand.blue : AsopoBrand.navy,
                  foregroundColor: Colors.white,
                  elevation: 0,
                  shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(8))),
              onPressed: widget.onLogin,
              child: const Text('Iniciar sesión')),
        ]),
      );

  Widget _buildList(bool dark, Color fg, Color muted, Color line) {
    final rows = <Widget>[];
    var total = 0;
    for (final g in widget.groups) {
      total += g.peers.length;
      final shown = g.peers.where(_match).toList();
      if (_filter.isNotEmpty && shown.isEmpty) continue;
      if (g.tag == null && g.peers.isEmpty) continue;
      final collapsed = _filter.isEmpty && _collapsed.contains(g.name);
      rows.add(_groupHeader(g, shown, collapsed, fg, muted));
      if (collapsed) continue;
      if (shown.isEmpty) {
        rows.add(Padding(
            padding: const EdgeInsets.fromLTRB(32, 2, 10, 6),
            child: Text('Sin equipos',
                style: TextStyle(
                    fontSize: 11.5,
                    fontStyle: FontStyle.italic,
                    color: muted))));
      }
      for (final p in shown) {
        rows.add(_peerRow(g, p, dark, fg, muted));
      }
    }
    if (rows.isEmpty) {
      rows.add(Padding(
          padding: const EdgeInsets.all(16),
          child: Text(
              _filter.isNotEmpty
                  ? 'Ningún equipo coincide con la búsqueda.'
                  : (total == 0
                      ? 'Todavía no hay equipos. Use los botones de arriba para añadir un equipo o crear un grupo.'
                      : ''),
              textAlign: TextAlign.center,
              style: TextStyle(fontSize: 12, color: muted, height: 1.35))));
    }
    return Column(children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(8, 8, 8, 4),
        child: SizedBox(
          height: 32,
          child: TextField(
            controller: _search,
            onChanged: (v) => setState(() => _filter = v.trim().toLowerCase()),
            style: TextStyle(fontSize: 12.5, color: fg),
            decoration: InputDecoration(
                isDense: true,
                hintText: 'Buscar equipo',
                hintStyle: TextStyle(fontSize: 12.5, color: muted),
                prefixIcon: Icon(Icons.search_rounded, size: 16, color: muted),
                prefixIconConstraints:
                    const BoxConstraints(minWidth: 30, minHeight: 30),
                contentPadding:
                    const EdgeInsets.symmetric(vertical: 8, horizontal: 8),
                enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(6),
                    borderSide: BorderSide(color: line)),
                focusedBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(6),
                    borderSide: const BorderSide(color: AsopoBrand.blue)),
                border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(6))),
          ),
        ),
      ),
      if (widget.error.isNotEmpty)
        Padding(
            padding: const EdgeInsets.fromLTRB(10, 2, 10, 2),
            child: Text(widget.error,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontSize: 11, color: AsopoBrand.red))),
      Expanded(
          child: ListView(
              padding: const EdgeInsets.only(bottom: 8), children: rows)),
    ]);
  }

  Widget _groupHeader(AsopoGroupItem g, List<AsopoPeerItem> shown,
      bool collapsed, Color fg, Color muted) {
    final on = shown.where((p) => p.online).length;
    return GestureDetector(
      onSecondaryTapDown: g.tag == null || !widget.canEdit
          ? null
          : (d) => widget.onGroupMenu(g, d.globalPosition),
      child: InkWell(
        onTap: () => setState(() {
          if (!_collapsed.remove(g.name)) _collapsed.add(g.name);
        }),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(6, 7, 10, 7),
          child: Row(children: [
            Icon(
                collapsed
                    ? Icons.chevron_right_rounded
                    : Icons.expand_more_rounded,
                size: 18,
                color: muted),
            Icon(
                g.tag == null
                    ? Icons.folder_open_rounded
                    : Icons.folder_rounded,
                size: 16,
                color: g.color ?? AsopoBrand.steel),
            const SizedBox(width: 6),
            Expanded(
                child: Text(g.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                        color: fg))),
            Tooltip(
                message: 'En línea / total',
                child: Text(on.toString() + '/' + shown.length.toString(),
                    style: TextStyle(fontSize: 11, color: muted))),
          ]),
        ),
      ),
    );
  }

  Widget _peerRow(
      AsopoGroupItem g, AsopoPeerItem p, bool dark, Color fg, Color muted) {
    final key = g.name + '|' + p.id;
    final selected = _selected == key;
    return GestureDetector(
      onSecondaryTapDown: (d) {
        setState(() => _selected = key);
        widget.onPeerMenu(p, d.globalPosition);
      },
      child: InkWell(
        onTap: () => setState(() => _selected = key),
        onDoubleTap: () => widget.onConnect(p),
        child: Container(
          color: selected
              ? AsopoBrand.blue.withOpacity(dark ? 0.24 : 0.14)
              : null,
          padding: const EdgeInsets.fromLTRB(31, 5, 10, 5),
          child: Row(children: [
            Tooltip(
                message: p.online ? 'En línea' : 'Desconectado',
                child: Container(
                    width: 9,
                    height: 9,
                    decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: p.online
                            ? AsopoBrand.green
                            : (dark
                                ? const Color(0xFF55627A)
                                : const Color(0xFFB6C0CE))))),
            const SizedBox(width: 9),
            Expanded(
                child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                  Text(p.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                          fontSize: 13,
                          color: p.online ? fg : fg.withOpacity(0.72))),
                  if (p.detail.isNotEmpty)
                    Text(p.detail,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(fontSize: 10.5, color: muted)),
                ])),
          ]),
        ),
      ),
    );
  }
}
