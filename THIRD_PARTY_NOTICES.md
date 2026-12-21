# Сторонние компоненты Vertune

Собственный код Vertune распространяется по [MIT](LICENSE). Ниже компоненты с отдельными условиями. Их уведомления также включены в портативный архив и установщик, где применимо.

| Компонент | Версия, источник и условия |
| --- | --- |
| AdAway | Неизменённый снимок [hosts.txt](https://github.com/AdAway/adaway.github.io/blob/40757f166b5d1534e67400b5b93f5c822ae84319/hosts.txt) от 15 декабря 2026 года, CC BY 3.0 Unported. [Источник и авторство](licenses/AdAway-NOTICE.txt) · [Лицензия](licenses/CC-BY-3.0.txt). Vertune отбирает правила при чтении, не меняя исходный список. |
| Lucide и Feather | Значки интерфейса; [ISC и применимый MIT](licenses/Lucide.txt). |
| Microsoft Edge WebView2 | x64 WebView2Loader.dll из SDK 1.0.2592.51. Среда WebView2 Runtime устанавливается отдельно. [Лицензия SDK](licenses/Microsoft.Web.WebView2-1.0.2592.51-LICENSE.txt) · [Уведомления](licenses/Microsoft.Web.WebView2-1.0.2592.51-NOTICE.txt) · [Документация Microsoft](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution). |
| Rust-библиотеки | Tao, Wry и другие зависимости зафиксированы в [Cargo.lock](Cargo.lock). [Сводка лицензий для Windows x64](licenses/cargo-windows-x64-notices.txt) относится к используемому графу зависимостей, независимо от номера версии Vertune в заголовке файла. |
| Xray-core | Опционален. Портативный архив с VPN содержит официальный [Xray-core 26.11.9](https://github.com/XTLS/Xray-core/releases/tag/v26.11.9), MPL-2.0. [Версия и контрольные суммы](release/xray-win64.json) · [Уведомления для зависимостей Xray](release/xray-notices). |
| NSIS | Инструмент сборки и основа офлайн-установщика. Для поставляемых частей действуют [условия NSIS](https://nsis.sourceforge.io/License), включая отдельные условия для модуля LZMA. |

Vertune не является продуктом или партнёром Microsoft, AdAway, Lucide или перечисленных проектов. Названия используются для обозначения компонентов.
