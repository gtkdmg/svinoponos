# Модели распознавания

Для сборки SvinoPonos 2.2.8 нужны две модели PaddleOCR PP-OCRv4 в формате ONNX (Apache License 2.0).
Скопируйте их из папки `models` рабочего архива в `rust\models`.

- `ch_PP-OCRv4_det_infer.onnx`
- `ch_PP-OCRv4_rec_infer.onnx`

Из того же архива скопируйте в `rust\ort` обе библиотеки Windows x64.

- `onnxruntime.dll`
- `onnxruntime_providers_shared.dll`

Эти четыре файла не входят в Git. Команда `build_rust.bat --test` проверяет комплект и распознавание
на контрольных данных. Старая копия в `rust_bin` для сборки не используется.

При ручном запуске тестов из `rust` задайте `SVINOPONOS_MODELS` как полный путь к каталогу моделей,
а `SVINOPONOS_ORT` как полный путь к файлу `onnxruntime.dll`. При явном выборе каталога модели
из других папок не подставляются.
