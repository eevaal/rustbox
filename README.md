# RustBox

Десктопный клиент sing-box для Windows. Интерфейс на React, TypeScript и Tailwind CSS работает в WebView2. Нативная часть на Rust через команды Tauri v2 управляет локальными данными, дочерним движком и настройками Windows.

Для разработки нужны Node.js 24, Rust MSVC, Visual Studio Build Tools (C++) и WebView2. Установите зависимости через `npm ci` и запустите `npm run tauri dev`. Проверки — `npm run build` и `cargo check --manifest-path src-tauri/Cargo.toml`.

Код RustBox распространяется по лицензии MIT. Внешний движок [sing-box](https://github.com/SagerNet/sing-box) распространяется отдельно по собственной лицензии.
