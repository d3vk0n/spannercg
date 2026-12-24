# Atlas for DeepSeek Harness

Install the matching dsh-atlas-local archive as a Harness bundle, then enable it. On first start the plugin downloads and verifies ONNX Runtime, multilingual E5 and the DeepSeek V3.2 tokenizer. Allow about 200 MiB of network traffic. It uses a local process for the lifetime of the plugin. A pre-existing Atlas MCP entry takes precedence.

1. Open http://127.0.0.1:17843/ and choose Projects.
2. Enter the absolute path to a Git repository and click Add project.
3. In Harness ask “Explain the main entry point and find its callers.”

For a standalone installation use the included CLI with the install command instead. Avoid installing both modes. Indexing and embeddings stay local. Model providers may receive code returned by MCP. Only connect trusted projects. Inferred calls and HTTP links require verification.

## Shared workflows / Общие рабочие процессы

Atlas 0.9.0 adds `atlas_orchestrate`, `atlas_next`, `atlas_report`, `atlas_verify` and `atlas_resume`. They keep the requirement, task plan, card revisions, recent evidence and fresh context in the local service, so another model or a new chat can continue through `atlas_resume`. `atlas_verify` performs static checks only; the agent must run tests separately. The `task` text passed to `atlas_orchestrate` is persisted as project memory: do not put secrets in it. Model names are optional report labels; Atlas does not choose an external model provider.

Atlas 0.9.0 добавляет единые инструменты `atlas_orchestrate`, `atlas_next`, `atlas_report`, `atlas_verify` и `atlas_resume`. Требование, план, ревизии карточек, последние доказательства и свежий контекст остаются в локальной службе, поэтому другая модель или новый чат продолжает работу через `atlas_resume`. `atlas_verify` выполняет только статические проверки; тесты запускает агент. Текст `task`, переданный в `atlas_orchestrate`, сохраняется как память проекта — не помещайте туда секреты. Название модели — необязательная метка отчёта; Atlas не выбирает внешнего провайдера модели.

Atlas 0.9.1 counts `team_task` and `atlas_*` calls in Statistics. For orchestration, saved tokens are the difference between the full prepared response before budgeting and what was actually sent; avoiding extra round trips is not counted as token savings.

Atlas 0.9.1 учитывает вызовы `team_task` и `atlas_*` в «Статистике». Для оркестратора сэкономленные токены — разница между полным подготовленным ответом до бюджета и фактически отправленным; сокращение числа обменов отдельно не считается токен-экономией.

## Переключатель Atlas / Atlas switch

Atlas 0.9.2 adds one switch at the top of the panel. With Atlas on, agents use every capability: MCP tools, the two skills, automatic context and team routing. With Atlas off, an agent behaves exactly like a stock Harness, Codex or DeepSeek client: the MCP server reports no tools and no instructions, calls are refused with a short explanation, the bundle unregisters its skills and its MCP entry, the `agent/pre-step` hook injects nothing, the prompt hook stays silent and background embedding pauses. The state is the marker file `~/.local/share/atlas/.disabled-atlas`, so the service, the plugin and standalone hooks share it. A switch reaches new agent steps within a few seconds — no restart. Indexing data, project memory and this page keep working, and switching back on restores tools and resumes vector work where it stopped. Per-skill and team switches stay available; the master switch overrides them.

В Atlas 0.9.2 вверху панели появился общий тумблер. Когда Atlas включён, агент использует все возможности: инструменты MCP, оба навыка, автоподбор контекста и маршрутизацию в команду. Когда выключен — агент ведёт себя как стандартный Harness, Codex или DeepSeek: у MCP-сервера нет инструментов и инструкций, вызовы отклоняются с пояснением, пакет снимает свои навыки и MCP-подключение, хук `agent/pre-step` ничего не добавляет, `prompt-hook` молчит, фоновый расчёт векторов приостановлен. Состояние хранится в файле-метке `~/.local/share/atlas/.disabled-atlas`, поэтому служба, плагин и автономные хуки видят одно значение. Переключение действует на новые шаги агента в течение нескольких секунд, перезапуск не нужен. Индекс, память проектов и эта страница продолжают работать; после включения инструменты возвращаются, векторы считаются дальше. Локальные переключатели навыков и «Команда Atlas» остаются, общий тумблер перекрывает их.

## Русский

Подключите пакет в DeepSeek Harness. Сразу после включения он скачает модели и запустит службу. Откройте http://127.0.0.1:17843/ и добавьте путь к Git-проекту. Пример запроса в чате — «Найди точку входа и покажи связанные тесты». Если глобальный MCP уже настроен, пакет не дублирует подключение. При обновлении пакета перезапустите Harness. Для автономной установки используйте команду install из пакета.

## Выбор модели

В панели «Модели» можно выбрать Multilingual E5 Small, Multilingual E5 Base, Jina Embeddings v2 Base Code или MiniLM. Для запросов на русском попробуйте E5 Base, для англоязычного поиска по сигнатурам — Jina Code. Новые модели скачиваются с Hugging Face только при выборе и проверяются по SHA-256. После переключения дождитесь пересчёта векторов.


## Automatic context / Автоподбор

Use the language selector to switch between English and Russian. Skills enables code navigation and review guidance. Restart Harness after changes. For an indexed local repository the pre-step hook searches the first 2000 characters of the prompt locally and adds up to five symbol references to the model context. You can combine E5 Base and Jina Code in Models.

Выберите язык в заголовке панели. В разделе «Навыки» можно отключить автоподбор и инструкции для ревью. При включённом автоподборе первые 2000 символов запроса обрабатываются локально, а до пяти ссылок на символы попадают в контекст модели. Для совместного поиска включите E5 Base + Jina Code в разделе «Модели».
