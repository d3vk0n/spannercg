# OpenCode в Windows

Скрипты подключают Atlas к OpenCode и держат локальную службу запущенной в Windows. Сейчас `atlas connect` поддерживает только `dsh`, `codex`, `claude` и `cursor`; OpenCode читает MCP-серверы из `~/.config/opencode/opencode.json`, а навыки — из `~/.agents/skills`.

## Файлы

- `atlas-mcp-launch.cjs` — MCP-лаунчер: проверяет `http://127.0.0.1:17843/health`, при необходимости запускает `atlas-local serve` скрыто и отдельно, ждёт до 20 секунд, затем запускает `atlas-local mcp`.
- `atlas-watchdog.vbs` — скрытый сторож для папки автозагрузки: каждые 30 секунд проверяет `/health` и поднимает `serve`, если служба упала. Если задан `ATLAS_WORKSPACE`, раз в ~10 минут запускает `atlas-auto-register.cjs`.
- `atlas-auto-register.cjs` — обходит одну или несколько рабочих папок (до двух уровней, так что подходят и `repo/`, и `ci/repo/`) и вызывает `atlas init` для Git-репозиториев, которых нет в `projects.txt`.

## Установка

1. Установите Atlas без DeepSeek Harness:

   ```powershell
   .\atlas.exe install --no-dsh
   ```

   Если установщик вывел `Access is denied` от `schtasks`, бинарник и ассеты уже установлены — не создалась только задача планировщика. Тогда используйте сторож в папке автозагрузки, описанный ниже.

2. Скопируйте три скрипта в `%USERPROFILE%\.local\share\atlas\`.

3. Из исходников Atlas скопируйте навыки туда, откуда их читает OpenCode:

   ```powershell
   xcopy /E /I atlas\plugin\skills\atlas-code "$env:USERPROFILE\.agents\skills\atlas-code"
   xcopy /E /I atlas\plugin\skills\atlas-review "$env:USERPROFILE\.agents\skills\atlas-review"
   ```

   Включите `atlas-code` и `atlas-review` в панели Atlas (**Skills**) или через локальный API:

   ```sh
   curl -X POST http://127.0.0.1:17843/manage \
     -H "X-Atlas: manage" -H "Origin: http://127.0.0.1:17843" \
     -H "Content-Type: application/json" \
     -d '{"op":"skill","skill":"atlas-code","enable":true}'
   ```

   Повторите для `atlas-review`. Включение пишет управляемые файлы навыков в `~/.dsh` — именно это проверяет `skills::status()`.

4. Добавьте MCP-сервер в `%USERPROFILE%\.config\opencode\opencode.json` в `mcp.servers`:

   ```json
   "atlas": {
     "type": "local",
     "command": [
       "node",
       "C:\\Users\\<user>\\.local\\share\\atlas\\atlas-mcp-launch.cjs"
     ],
     "codemode": false
   }
   ```

   Отключите другие MCP-серверы графов кода (например, `codegraph`), чтобы модель не выбирала между двумя пересекающимися наборами инструментов.

5. Необязательный сторож: скопируйте `atlas-watchdog.vbs` в `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup` и укажите рабочую папку:

   ```powershell
   setx ATLAS_WORKSPACE "D:\path\to\workspace"
   ```

   Если `node` недоступен в `PATH` при входе в Windows, задайте `ATLAS_NODE` полным путём к `node.exe`. Переменные `ATLAS_HOME`, `ATLAS_EXE` и `ATLAS_PROJECTS` переопределяют пути по умолчанию.

6. Откройте новую сессию OpenCode — `atlas_projects` должен показать проиндексированные корни.

## Актуальность и ограничения

- Служба следит за каждым зарегистрированным корнем через `notify` (задержка 450 мс) и раз в 5 минут делает полный перескан; при старте вызывает `sync` для каждого корня. Правки, переключение веток и `pull`, сделанные вами или инструментами, обновляют индекс автоматически, эмбеддинги пересчитываются в фоне.
- Atlas сам не делает `git fetch` и `git pull`: индекс отражает текущее рабочее дерево.
- В OpenCode доступны MCP-инструменты и навыки `atlas-code` / `atlas-review`, но нет автоматической подстановки контекста в каждый шаг (этот хук есть только для DeepSeek Harness, Codex и Claude Code).
