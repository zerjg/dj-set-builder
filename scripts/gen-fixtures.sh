#!/usr/bin/env bash
# Генерирует маленькую тестовую библиотеку в fixtures/library (этап 2, LIB-02/LIB-04).
# Только синтетические синусы, моно, низкая частота дискретизации. Идемпотентно: папка пересоздаётся.
# Требуется ffmpeg с libmp3lame и libvorbis. Файлы детерминированные (bitexact): повторный запуск
# даёт те же байты, в git нет лишних изменений.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/fixtures/library"

command -v ffmpeg >/dev/null || { echo "ffmpeg не найден" >&2; exit 1; }

# Нужные кодировщики: без них ffmpeg падает посреди генерации с невнятной ошибкой.
ENCODERS="$(ffmpeg -hide_banner -encoders 2>/dev/null)"
for enc in libmp3lame libvorbis aac alac flac pcm_s16le pcm_s16be; do
  if ! grep -qE "^ [A-Z.]+ ${enc}( |$)" <<<"$ENCODERS"; then
    echo "В ffmpeg нет кодировщика $enc (нужны libmp3lame и libvorbis: brew install ffmpeg)" >&2
    exit 1
  fi
done

rm -rf "$OUT"
mkdir -p "$OUT"

# gen <файл> <частота Гц> <секунды> <ffmpeg-аргументы кодека/тегов...>
gen() {
  local file="$1" freq="$2" dur="$3"
  shift 3
  mkdir -p "$(dirname "$OUT/$file")"
  ffmpeg -nostdin -loglevel error -y \
    -f lavfi -i "sine=frequency=${freq}:duration=${dur}:sample_rate=11025" \
    -ac 1 -fflags +bitexact -flags:a +bitexact "$@" "$OUT/$file"
}

MP3=(-c:a libmp3lame -b:a 16k -write_xing 0 -id3v2_version 3)

# Корень: натуральная сортировка, теги, скрытые файлы.
gen "Track 2.mp3"  220 1 "${MP3[@]}" -map_metadata -1
gen "Track 10.mp3" 262 1 "${MP3[@]}" -map_metadata -1
gen "Tagged.mp3"   330 2 "${MP3[@]}" -map_metadata -1 \
  -metadata title="Тестовый трек" -metadata artist="Тест Артист" \
  -metadata TBPM=128 -metadata TKEY=Am
gen ".hidden.mp3"       440 1 "${MP3[@]}" -map_metadata -1
gen "._Track 1.mp3"     440 1 "${MP3[@]}" -map_metadata -1

# Разогрев: кириллица, вложенная папка.
gen "Разогрев/01 Intro.wav"          196 1 -c:a pcm_s16le -map_metadata -1
gen "Разогрев/02 Медленный.flac"     247 1 -c:a flac -map_metadata -1
gen "Разогрев/Вложенная папка/Deep.m4a" 294 1 -c:a aac -b:a 24k -map_metadata -1

# Peak Time: пробел в имени, остальные форматы.
gen "Peak Time/Track 2.aiff"   349 1 -c:a pcm_s16be -map_metadata -1
gen "Peak Time/Track 10.ogg"   392 1 -c:a libvorbis -q:a -1 -map_metadata -1
gen "Peak Time/Lossless.m4a"   415 1 -c:a alac -map_metadata -1
gen "Peak Time/Raw.aac"        466 1 -c:a aac -b:a 24k -f adts -map_metadata -1

# Папки без музыки: пустая (.gitkeep скрытый, сканер его игнорирует) и только с неподдерживаемым файлом.
mkdir -p "$OUT/Empty" "$OUT/Docs"
: > "$OUT/Empty/.gitkeep"
echo "это не музыка" > "$OUT/Docs/notes.txt"

echo "Готово: $OUT ($(du -sk "$OUT" | cut -f1) КБ)"
