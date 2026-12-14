import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/desktop/widgets/asopo_notice.dart';
import 'package:flutter_test/flutter_test.dart';

Future<void> _font(String family, List<String> files) async {
  final loader = FontLoader(family);
  var any = false;
  for (final f in files) {
    final file = File(f);
    if (file.existsSync()) {
      final bytes = file.readAsBytesSync();
      loader.addFont(Future.value(ByteData.view(bytes.buffer)));
      any = true;
    }
  }
  if (any) await loader.load();
}

void main() {
  setUpAll(() async {
    await _font('Segoe UI', [
      'C:/Windows/Fonts/segoeui.ttf',
      'C:/Windows/Fonts/seguisb.ttf',
      'C:/Windows/Fonts/segoeuib.ttf',
      'C:/Windows/Fonts/segoeuii.ttf',
    ]);
    final root = Platform.environment['FLUTTER_ROOT'] ?? '';
    await _font('MaterialIcons', [
      '$root/bin/cache/artifacts/material_fonts/MaterialIcons-Regular.otf',
    ]);
  });

  Future<void> shot(WidgetTester tester, String name, Size size,
      Brightness brightness, Widget child) async {
    tester.view.devicePixelRatio = 2.0;
    tester.view.physicalSize = size * 2.0;
    addTearDown(tester.view.reset);
    final dark = brightness == Brightness.dark;
    await tester.pumpWidget(MaterialApp(
        debugShowCheckedModeBanner: false,
        theme: ThemeData(
            brightness: brightness,
            fontFamily: 'Segoe UI',
            scaffoldBackgroundColor:
                dark ? const Color(0xFF18191E) : const Color(0xFFFFFFFF)),
        home: Scaffold(body: child)));
    await tester.pump(const Duration(milliseconds: 300));
    await expectLater(find.byType(MaterialApp),
        matchesGoldenFile('asopo_preview/$name.png'));
  }

  test('routing keeps requests distinct from active sessions', () {
    AsopoNoticeMode mode(int n, int wait, {bool desktop=true, bool details=false, bool attention=false}) =>
      asopoNoticeMode(live: n, waiting: wait, desktopRequest: desktop, details: details, attention: attention);
    expect(mode(0,0), AsopoNoticeMode.idle);
    expect(mode(1,1), AsopoNoticeMode.request);
    expect(mode(1,0), AsopoNoticeMode.active);
    expect(mode(2,0), AsopoNoticeMode.active);
    expect(mode(2,1), AsopoNoticeMode.details);
    expect(mode(2,2), AsopoNoticeMode.details);
    expect(mode(1,1,desktop:false), AsopoNoticeMode.details);
    expect(mode(1,0,attention:true), AsopoNoticeMode.details);
    expect(mode(1,0,details:true), AsopoNoticeMode.details);
  });
  test('ordinary sessions stay compact; live calls and switch requests expand', () {
    bool expand(bool incoming, bool call, bool swap) => asopoNeedsAttention(
      incomingCall: incoming, inCall: call, fromSwitch: swap);
    expect(expand(false, false, false), isFalse);
    expect(expand(true, false, false), isTrue);
    expect(expand(false, true, false), isTrue);
    expect(expand(false, false, true), isTrue);
    final code = File('lib/desktop/pages/server_page.dart').readAsStringSync();
    final decision = code.split('attention: live.any').last.split('if (mode ==').first;
    expect(decision, contains('asopoNeedsAttention('));
    expect(decision, isNot(contains('c.privacyMode')));
  });
  int stops=0, opens=0, accepts=0, moves=0;
  Widget notice(AsopoNoticeMode mode,{int n=1, bool allow=true}) => AsopoNotice(
    mode:mode, count:n, peer:'Soporte · 123 456 789',
    onMove:(){moves++;},onDetails:(){opens++;},onStop:(){stops++;},
    onAllow:allow ? (){accepts++;}:null);
  for(final theme in Brightness.values){
    testWidgets('bar ${theme.name}',(t) async {
      stops=opens=accepts=moves=0;
      await shot(t,'barra-${theme.name}',asopoBarSize,theme,notice(AsopoNoticeMode.active));
      expect(find.text('Aceptar'),findsNothing);
      await t.tap(find.text('Asistencia en curso')); await t.pumpAndSettle();
      await t.drag(find.byIcon(Icons.drag_indicator_rounded),const Offset(60,0)); await t.pumpAndSettle();
      await t.tap(find.text('Desconectar')); await t.pumpAndSettle();
      expect([stops,opens,accepts,moves],[1,1,0,1]);
    });
    testWidgets('consent ${theme.name}',(t) async {
      stops=opens=accepts=moves=0;
      await shot(t,'permiso-${theme.name}',asopoAskSize,theme,notice(AsopoNoticeMode.request));
      expect(accepts,0);
      await t.tap(find.text('Permisos')); await t.pumpAndSettle();
      await t.tap(find.text('Cancelar')); await t.pumpAndSettle();
      expect([stops,opens,accepts],[1,1,0]);
      await t.tap(find.text('Aceptar'));await t.pumpAndSettle();
      expect(accepts,1);
    });
  }
  testWidgets('multiple sessions', (t) async {
    stops=0;
    await shot(t,'barra-varias',asopoBarSize,Brightness.light,notice(AsopoNoticeMode.active,n:2));
    expect(find.text('2 sesiones'),findsOneWidget);
    await t.tap(find.text('Desconectar todo'));await t.pumpAndSettle();expect(stops,1);
  });
  testWidgets('password only: cannot grant access', (t) async {
    await t.pumpWidget(MaterialApp(home:Scaffold(body:notice(AsopoNoticeMode.request,allow:false))));
    expect(find.text('Aceptar'),findsNothing);expect(find.text('Cancelar'),findsOneWidget);
  });
  testWidgets('large type and long name keep local controls visible', (t) async {
    t.view.devicePixelRatio = 1;
    t.view.physicalSize = asopoAskSize;
    addTearDown(t.view.reset);
    await t.pumpWidget(MaterialApp(home: MediaQuery(data:const MediaQueryData(textScaler:TextScaler.linear(1.5)),
       child:Scaffold(body:AsopoNotice(mode:AsopoNoticeMode.request,
         onMove:(){}, onDetails:(){}, onAllow:(){}, onStop:(){}, peer:'X'*100)))));
    expect(find.text('Cancelar').hitTestable(),findsOneWidget);
    expect(find.text('Aceptar').hitTestable(),findsOneWidget);
    expect(t.takeException(),isNull);
  });
}
