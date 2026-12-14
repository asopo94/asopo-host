import 'dart:io';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:window_manager/window_manager.dart';
import 'asopo_notice.dart';

final asopoNoticeWindow = AsopoNoticeWindow();

// Serialize native resizes. Avoid moving the user's bar on each heartbeat.
class AsopoNoticeWindow {
  static const _host = MethodChannel('org.rustdesk.rustdesk/host');
  Size _target = asopoBarSize;
  bool _ready = false;
  Future<void> _queue = Future.value();

  Future<void> start() {
    _ready = true;
    return resize(_target);
  }

  Future<void> resize(Size size) {
    _target = size;
    if (!_ready) return Future.value();
    return _queue = _queue.then((_) async {
      if (size != _target) return;
      try {
        if (Platform.isWindows) {
          final shown = await _host.invokeMethod<bool>('showAsopoNotice',
            {'width': size.width.round(), 'height': size.height.round()});
          if (shown == true) return;
        } else {
          await windowManager.setSizeAlignment(size, Alignment.topRight);
          if (Platform.isMacOS) {
            if (await _host.invokeMethod<bool>('showAsopoNotice') == true) return;
          } else {
            await windowManager.show(inactive: true);
            return;
          }
        }
      } catch (e) {
        debugPrint('Asopo: no se pudo presentar la barra nativa: $e');
      }
      // A visible, focused window is preferable to a missing indicator.
      await windowManager.setSizeAlignment(size, Alignment.topRight);
      await windowManager.setAlwaysOnTop(true);
      await windowManager.show();
    }).catchError((Object error) async {
      debugPrint('Asopo: recuperación de la barra: $error');
      await windowManager.show();
    });
  }
}
