# Atlas for DeepSeek Harness

Install the matching dsh-atlas-local archive as a Harness bundle, then enable it. On first start the plugin downloads and verifies ONNX Runtime, multilingual E5 and the DeepSeek V3.2 tokenizer. Allow about 200 MiB of network traffic. It uses a local process for the lifetime of the plugin. A pre-existing Atlas MCP entry takes precedence.

1. Open http://127.0.0.1:17843/ and choose Projects.
2. Enter the absolute path to a Git repository and click Add project.
3. In Harness ask “Explain the main entry point and find its callers.”

For a standalone installation use the included CLI with the install command instead. Avoid installing both modes. Indexing and embeddings stay local. Model providers may receive code returned by MCP. Only connect trusted projects. Inferred calls and HTTP links require verification.

## Русский

Подключите пакет в DeepSeek Harness. Сразу после включения он скачает модели и запустит службу. Откройте http://127.0.0.1:17843/ и добавьте путь к Git-проекту. Пример запроса в чате — «Найди точку входа и покажи связанные тесты». Если глобальный MCP уже настроен, пакет не дублирует подключение. При обновлении пакета перезапустите Harness. Для автономной установки используйте команду install из пакета.

## Выбор модели

В панели «Модели» можно выбрать Multilingual E5 Small, Multilingual E5 Base, Jina Embeddings v2 Base Code или MiniLM. Для запросов на русском попробуйте E5 Base, для англоязычного поиска по сигнатурам — Jina Code. Новые модели скачиваются с Hugging Face только при выборе и проверяются по SHA-256. После переключения дождитесь пересчёта векторов.


## Automatic context / Автоподбор

Use the language selector to switch between English and Russian. Skills enables code navigation and review guidance. Restart Harness after changes. For an indexed local repository the pre-step hook searches the first 2000 characters of the prompt locally and adds up to five symbol references to the model context. You can combine E5 Base and Jina Code in Models.

Выберите язык в заголовке панели. В разделе «Навыки» можно отключить автоподбор и инструкции для ревью. При включённом автоподборе первые 2000 символов запроса обрабатываются локально, а до пяти ссылок на символы попадают в контекст модели. Для совместного поиска включите E5 Base + Jina Code в разделе «Модели».
