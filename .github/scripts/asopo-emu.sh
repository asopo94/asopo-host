#!/usr/bin/env bash
# Asopo Host Android: tableta virtual Android 8.1 de 600x1024 a 160 ppp, como la FAS 750 (HSG1441).
# Todo lo que sale de aquí va CIFRADO al artefacto: el registro público solo muestra pasos y el ID.
# 20261229: repetición con el lector del esquema en texto corregido (el Host lo envía comprimido con zstd).
set -uo pipefail
R="$PWD/results"; mkdir -p "$R"
SDK="${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}"
export ANDROID_SDK_ROOT="$SDK" ANDROID_HOME="$SDK"
export PATH="$SDK/cmdline-tools/latest/bin:$SDK/platform-tools:$SDK/emulator:$PATH"
# Las cmdline-tools nuevas no guardan el AVD donde lo busca el emulador: fijar la misma carpeta para ambos.
export ANDROID_USER_HOME="$HOME/.android" ANDROID_EMULATOR_HOME="$HOME/.android" ANDROID_AVD_HOME="$HOME/.android/avd"
mkdir -p "$ANDROID_AVD_HOME"
IMG="system-images;android-27;default;x86_64"
PKG=es.asopo.host; K=com.carriez.flutter_hbb
step() { echo "== $(date +%H:%M:%S) $*"; }
step sdk
yes | sdkmanager --licenses >/dev/null 2>&1 || true
sdkmanager --install emulator platform-tools "$IMG" >/dev/null 2>&1 || { echo "::error::sdkmanager"; exit 1; }
echo no | avdmanager create avd -n fas -k "$IMG" --force >/dev/null 2>&1 || { echo "::error::avdmanager"; exit 1; }
CFG="$ANDROID_AVD_HOME/fas.avd/config.ini"
[ -f "$CFG" ] || CFG=$(find "$HOME" -path "*fas.avd/config.ini" 2>/dev/null | head -1)
[ -n "$CFG" ] && [ -f "$CFG" ] || { echo "::error::no se encuentra el AVD"; exit 1; }
export ANDROID_AVD_HOME="$(dirname "$(dirname "$CFG")")"; ls "$ANDROID_AVD_HOME"
echo "   AVD: $CFG"
sed -i -E '/^(hw\.lcd\.(width|height|density)|hw\.ramSize|disk\.dataPartition\.size|hw\.gpu\.(enabled|mode)|hw\.keyboard|skin\.|showDeviceFrame)/d' "$CFG"
printf '%s\n' hw.lcd.width=600 hw.lcd.height=1024 hw.lcd.density=160 hw.ramSize=2048 disk.dataPartition.size=4G \
  hw.gpu.enabled=yes hw.gpu.mode=swiftshader_indirect hw.keyboard=yes showDeviceFrame=no >> "$CFG"
step emulador
nohup emulator -avd fas -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect \
  -camera-back none -camera-front none > "$R/emulator.txt" 2>&1 & EMU=$!
boot() { timeout 240 adb wait-for-device || return 1; for i in $(seq 1 150); do [ "$(timeout 10 adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && return 0; kill -0 $EMU 2>/dev/null || return 1; sleep 2; done; return 1; }
boot || { echo "::error::el emulador no arranca"; tail -30 "$R/emulator.txt"; exit 1; }
step "arrancado; idioma italiano"
adb root >/dev/null 2>&1; sleep 4; timeout 60 adb wait-for-device
adb shell setprop persist.sys.locale it-IT; adb reboot; sleep 10
boot || { echo "::error::reinicio de idioma"; tail -30 "$R/emulator.txt"; exit 1; }
adb root >/dev/null 2>&1; sleep 4; timeout 60 adb wait-for-device
echo "   idioma: $(adb shell getprop persist.sys.locale | tr -d '\r')"
adb shell svc power stayon true; adb shell settings put system screen_off_timeout 2147483647
adb shell settings put global window_animation_scale 0; adb shell settings put global transition_animation_scale 0
adb shell input keyevent 82 >/dev/null 2>&1
{ adb shell wm size; adb shell wm density; adb shell getprop ro.build.version.release; } > "$R/pantalla.txt" 2>&1
shot() { adb exec-out screencap -p > "$R/$1.png" 2>/dev/null; adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 && adb pull /sdcard/ui.xml "$R/$1.xml" >/dev/null 2>&1; }
tap() { local f="$R/$1.xml"; shift; local xy; xy=$(python3 .github/scripts/asopo-ui.py "$f" "$@") || { echo "   no encontrado: $*"; return 1; }; echo "   toque $xy ($*)"; adb shell input tap $xy; sleep 3; }
step instalar
adb install -r -g app.apk > "$R/install.txt" 2>&1 || { echo "::error::instalación"; exit 1; }
D=/sdcard/Android/data/$PKG/files; adb shell mkdir -p "$D"
printf '%s' "$ASOPO_EMU_PASSWORD" | adb shell "cat > $D/asopo-test-password"
if [ "${GRANT_PROJECTION:-1}" = 1 ]; then adb shell appops set $PKG PROJECT_MEDIA allow; else echo "   sin conceder la captura por adb (como la FAS)"; fi
adb shell appops set $PKG SYSTEM_ALERT_WINDOW allow
adb shell dumpsys deviceidle whitelist +$PKG >/dev/null 2>&1
adb shell settings put secure enabled_accessibility_services $PKG/$K.InputService
adb shell settings put secure accessibility_enabled 1
adb logcat -c; nohup adb logcat -v threadtime > "$R/logcat.txt" 2>&1 & LOGCAT=$!
step "arranque como al encender (sin abrir la app)"
adb shell am broadcast -a $K.DEBUG_BOOT_COMPLETED -n $PKG/$K.BootReceiver > "$R/boot.txt" 2>&1
sleep 25; shot 01-tras-encendido
idv() { adb shell "find /data/data/$PKG -name '*.toml' -exec grep -h '^id *= ' {} + 2>/dev/null" | head -1 | tr -dc '0-9'; }
echo "ID_EMULADOR_ARRANQUE=$(idv)"
adb shell dumpsys activity services $PKG > "$R/services-1.txt" 2>&1
if [ "${REPRO_FAS:-0}" = 1 ]; then
  ap() { echo "   appops PROJECT_MEDIA: $(adb shell appops get $PKG PROJECT_MEDIA | tr -d '\r')"; }
  fase() { local nombre=$1 min=$2; step "FASE $nombre ($min min)"; ap; local fin=$(( $(date +%s) + min*60 )) n=0
    while [ "$(date +%s)" -lt "$fin" ]; do n=$((n+1)); [ $((n % 4)) -eq 1 ] && shot "f$nombre-$(printf %02d $n)"; sleep 15; done; }
  shot r0-tras-encendido; ap
  fase A 6
  step "aceptar captura: Non mostrare più + Inizia ora"
  shot r1-dialogo
  tap r1-dialogo any 'Non mostrare|Don.t show' && shot r2-casilla
  tap r2-casilla any '^AVVIA ADESSO|^Avvia adesso|^INIZIA ORA|^START NOW|^Start now' || tap r2-casilla id 'button1$'
  sleep 3; shot r3-aceptado; ap
  fase B 6
  step "reinicio real"
  adb reboot; sleep 10
  boot || { echo "::error::reinicio"; exit 1; }
  adb root >/dev/null 2>&1; sleep 4; timeout 60 adb wait-for-device
  sleep 40; shot r4-tras-reinicio; ap
  fase C 8
  step "recoger registros"
  adb pull "/sdcard/Android/data/$PKG/files/Asopo Host/Logs" "$R/rust-logs" >/dev/null 2>&1 || echo "   sin registros de la app"
  kill $LOGCAT 2>/dev/null; adb logcat -d -v threadtime > "$R/logcat-tras-reinicio.txt" 2>&1; adb emu kill >/dev/null 2>&1
  exit 0
fi
step "abrir la app"
adb shell am start -n $PKG/$K.MainActivity >/dev/null 2>&1; sleep 15; shot 02-app
echo "ID_EMULADOR=$(idv)"
adb shell input keyevent 3; sleep 3; shot 03-escritorio
step "ventana de prueba de ${TEST_MINUTES:-25} min (conexiones desde fuera)"
start=$(date +%s); end=$(( start + ${TEST_MINUTES:-25}*60 )); n=0; sec=0
while [ "$(date +%s)" -lt "$end" ]; do
  n=$((n+1)); [ $((n % 4)) -eq 1 ] && shot "w-$(printf %03d $n)"
  el=$(( $(date +%s) - start ))
  # Asopo 20261228: ventana protegida (FLAG_SECURE, confirmar PIN) entre los minutos 8 y 14 de la prueba,
  # para comprobar desde fuera el esquema de accesibilidad cuando la captura llega en negro.
  if [ $sec = 0 ] && [ $el -ge 480 ]; then sec=1; step "pantalla protegida: confirmar PIN"
    adb shell locksettings set-pin 1234 > "$R/pin.txt" 2>&1
    adb shell am start -a android.app.action.SET_NEW_PASSWORD >> "$R/pin.txt" 2>&1; sleep 5; shot s1-protegida
    adb shell dumpsys window windows | grep -E 'mCurrentFocus|mFocusedApp|SECURE' | head -8 > "$R/secure.txt" 2>&1
    echo "   foco: $(grep -c SECURE "$R/secure.txt") ventanas SECURE"
  fi
  # Asopo 20261229: red lenta y con retardo (como la Wi-Fi de la FAS) entre los minutos 10 y 13.
  if [ $sec = 1 ] && [ "${red:-0}" = 0 ] && [ $el -ge 600 ]; then red=1; step "red mala: subida 40 kbit/s, retardo 100-400 ms"
    { adb emu network speed 40:400; adb emu network delay 100:400; adb emu network status; } > "$R/red.txt" 2>&1; cat "$R/red.txt"
  fi
  if [ "${red:-0}" = 1 ] && [ $el -ge 780 ]; then red=2; step "red normal"
    { adb emu network speed full; adb emu network delay none; adb emu network status; } >> "$R/red.txt" 2>&1
  fi
  if [ $sec = 1 ] && [ $el -ge 840 ]; then sec=2; step "fin de pantalla protegida"
    adb shell input keyevent 3; sleep 2; adb shell locksettings clear --old 1234 >> "$R/pin.txt" 2>&1; shot s2-tras-protegida
  fi
  # Asopo 20261228: instalar encima (como una actualización remota) y ver si el servicio vuelve solo.
  if [ $sec = 2 ] && [ $el -ge 960 ]; then sec=3; step "actualizar la app encima"
    adb install -r app.apk > "$R/reinstall.txt" 2>&1; sleep 30
    adb shell dumpsys activity services $PKG > "$R/services-tras-actualizar.txt" 2>&1
    echo "   servicios tras actualizar: $(grep -c 'MainService' "$R/services-tras-actualizar.txt")"; shot s3-tras-actualizar
  fi
  { echo "--- $(date +%T)"; adb shell dumpsys media_projection; } >> "$R/media_projection.txt" 2>&1
  sleep 15
done
adb shell dumpsys activity services $PKG > "$R/services-2.txt" 2>&1
step "selector de carpetas desde la app (Cambiar ruta)"
adb shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS >/dev/null 2>&1
adb shell am start -n $PKG/$K.MainActivity >/dev/null 2>&1; sleep 8; shot h1-app
tap h1-app any 'Compartir pantalla' && shot h2-compartir
# «Cambiar ruta» va dentro de la tarjeta Permisos (Flutter la funde en un solo nodo): toque calibrado.
ok=0
if grep -q 'Cambiar ruta' "$R/h2-compartir.xml" 2>/dev/null; then
  echo "   toque 300 503 (Cambiar ruta, calibrado)"; adb shell input tap 300 503; sleep 3; shot h3-dialogo
  if tap h3-dialogo any '^Otras carpetas'; then ok=1; shot p1-selector; fi
fi
if [ $ok = 1 ]; then
  :
else
  adb shell am start -a android.intent.action.OPEN_DOCUMENT_TREE >/dev/null 2>&1; sleep 5; shot p1-selector
fi
tap p1-selector desc 'Altre opzioni|More options' && shot p2-menu
tap p2-menu text 'Mostra memoria interna|Show internal storage' && shot p3-tras-mostrar
tap p3-tras-mostrar desc 'Mostra nodi principali|Show roots' && shot p4-raices
tap p4-raices text 'Android SDK|HSG|Hannspree|x86|Memoria interna|Internal storage' && shot p5-raiz
tap p5-raiz text '^SELEZIONA|^Seleziona|^SELECT|^Select|^USA QUESTA|^Usa questa' && shot p6-tras-seleziona
tap p6-tras-seleziona text '^CONSENTI|^Consenti|^ALLOW|^Allow' && shot p7-final
sleep 3; shot p7b-tras-elegir
adb shell am start -n $PKG/$K.MainActivity >/dev/null 2>&1; sleep 6; shot p8-app
step "recoger registros"
adb pull "/sdcard/Android/data/$PKG/files/Asopo Host/Logs" "$R/rust-logs" >/dev/null 2>&1 || echo "   sin registros de la app"
adb shell "ls -lR /sdcard/Android/data/$PKG/files" > "$R/files.txt" 2>&1
kill $LOGCAT 2>/dev/null; adb emu kill >/dev/null 2>&1
ls "$R" | wc -l
