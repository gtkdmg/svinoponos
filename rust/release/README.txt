SvinoPonos 2.2.8 для Silver Palace
Windows 10 (версия 2004 и новее) и Windows 11, 64 бита

Первый запуск
1. Распакуйте весь архив в папку с правом записи. Сохраните рядом с svinoponos.exe
   обе библиотеки ONNX Runtime и папку models с двумя файлами .onnx.
2. Запустите svinoponos.exe, откройте игру в окне без рамки и пройдите калибровку.
   Если вы собрали отдельный тестовый комплект, запускайте его через Start-Test.cmd.
3. Выберите маршрут, нажмите «Старт» и вернитесь в игру. Профиль выбирается по UID.
   Если положение долго не определяется, откройте игровую карту клавишей M и закройте её.

Мини-карта и маршрут
- Значки, цвета и фильтры совпадают с картой в приложении. Чтобы убрать только линию,
  откройте «Настройки» → «Мини-карта» и выключите «Пунктир до цели».
  Метки и треугольный указатель на далёкую цель останутся видны.
- При обновлении сохраняется прежний стиль меток. Для перехода с кругов на значки выберите
  «Настройки» → «Мини-карта» → «Вид маркеров» → «Значки по виду задания».
- Отдельная стрелка настраивается в разделе «Стрелка», автосбор и порядок обхода — в «Маршруте».
- После загрузки, телепортации и перехода между этажами дайте программе определить позицию.

Данные и обновления
Перед ручным обновлением откройте «Настройки» → «Профиль» → «Открыть папку данных».
Закройте программу и сделайте копию этой папки. Сохраните её содержимое при замене файлов.
Обычно данные хранятся в data рядом с программой, при отсутствии прав записи — в
%LOCALAPPDATA%\SvinoPonos. Имена файлов в profiles содержат UID. Не публикуйте эту папку.

Во время навигации кадры обрабатываются в памяти. Программа не читает память игры
и не управляет персонажем. Проверка обновлений на GitHub выполняется с вашего согласия.
Карту и точки можно обновить из локального кэша браузера.

-------------------------------------------------------------------------------

SvinoPonos 2.2.8 for Silver Palace
64-bit Windows 10 (version 2004 or later) or Windows 11

First run
1. Extract the entire archive to a writable folder. Keep both ONNX Runtime DLLs
   and the models folder with its two .onnx files next to svinoponos.exe.
2. Run svinoponos.exe, use borderless window mode in the game and complete calibration.
   If you built a separate test package, start it with Start-Test.cmd.
3. Pick a route, press Start and switch back to the game. Your UID selects the profile.
   If tracking takes a while, press M to open the in-game map, then close it.

Minimap and route
- Icons, colors and filters match the map in the app. To hide just the line, turn off
  Dotted line to target under Settings → Minimap. Markers and the triangle pointing
  to distant targets stay visible.
- Upgrading keeps your marker style. To switch from circles to icons, go to
  Settings → Minimap → Marker style → Icons by task type.
- Use Arrow for the separate navigation arrow and Route for automatic marking and route order.
- Allow time for a fresh position fix after loading, teleporting or changing floors.

Data and updates
Before a manual update, open Settings → Profile → Open data folder. Close the app and
back up that folder. Preserve its contents when replacing the program files. Data normally
lives in the data folder next to the app. If that location is read-only, the app uses
%LOCALAPPDATA%\SvinoPonos. File names in profiles contain your UID. Keep the folder private.

Navigation processes frames in memory. The app does not read game memory or control
your character. GitHub update checks require your consent. Map and marker updates
can use the local browser cache.

Авторы / Authors
SvinoPonos contributors, MemoryHazy313
MIT (LICENSE.txt) · THIRD-PARTY-NOTICES.txt
