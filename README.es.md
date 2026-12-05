<h1 align="center">QuietNext</h1>

<p align="center">
  <b>Notas y base de conocimiento nativas, primero lo local.</b><br>
  Un espacio de trabajo dibujado de forma nativa con Rust + GPUI donde documentos de texto enriquecido, Markdown, tablas de datos, pizarras, calendario y recordatorios viven en tu propio ordenador.
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · Español
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="Última versión"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Windows, macOS y Linux">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="Licencia MIT"></a>
</p>

---

## Descripción

QuietNext es una aplicación de notas local-first dibujada de forma nativa con **Rust + GPUI**. Los documentos de texto enriquecido, el Markdown, las tablas de datos, las pizarras, el calendario y los recordatorios comparten un mismo espacio de trabajo, y todo se guarda en tu ordenador.

No hay cuenta, no usa la red por defecto y no depende de Electron ni de un WebView. Cada carpeta de la barra lateral es una carpeta real del disco, y cada documento es un archivo que puedes copiar y sincronizar por separado.

## Funciones

- **Escritura**: documentos de texto enriquecido y Markdown juntos: títulos, listas, tareas, citas, bloques destacados, columnas, tablas, código, ecuaciones LaTeX, imágenes, adjuntos y portadas. Atajos de Markdown y menú de inserción con `/`.
- **Asistente de IA**: panel a la derecha para conversar, pulir y reescribir. Puede citar el documento abierto y el texto seleccionado, cargar habilidades `SKILL.md` e insertar la respuesta en el cursor. Si la respuesta llega al límite de longitud, continúa sola.
- **Diario**: el botón **Diario** de la barra de inicio muestra a pantalla completa una frase o una nota al día; se ajusta en Ajustes › Diario.
- **Tablas de datos**: vistas de tabla, tablero, galería y cronología, con propiedades y tipos de campo propios, e importación y exportación de CSV.
- **Pizarras**: pizarra basada en Excalidraw, como bloque dentro de una página o como archivo `.excalidraw` independiente.
- **Vista previa de adjuntos**: los PDF se dibujan enteros con el motor PDF de Windows y los documentos de Office usan las miniaturas del sistema.
- **Organización y sincronización**: carpetas reales y anidadas; sincronización por WebDAV o S3 (subir, bajar, bidireccional y automática cada cinco minutos); los conflictos pueden conservar ambos lados, preferir este ordenador, preferir la nube o dejar ganar al más reciente.
- **Sobrescribir la nube / este ordenador**: reemplaza la nube con esta biblioteca, o esta biblioteca con la nube. Ambos piden confirmación y hacen copia de seguridad antes.
- **Documentos duplicados**: Ajustes › Documentos › Documentos duplicados busca documentos con el mismo título y texto, conserva el más antiguo de cada grupo y mueve el resto a la papelera.
- **Cifrado, apertura aleatoria, calendario, interfaz multilingüe y temas incluidos o propios.**

## Descarga

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| Plataforma | Paquete | Requisitos |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 o posterior |
| macOS | Compilar desde el código | macOS 13 o posterior |
| Linux | Compilar desde el código | Escritorio x86_64 moderno |

## Datos y privacidad

- La biblioteca está en `Documentos/QuietNext` por defecto y puede cambiarse en el primer inicio.
- Los metadatos, el historial de versiones y la configuración de sincronización viven en `.quiet/` dentro de la biblioteca.
- No hay telemetría y no se sube el contenido de los documentos.
- Las credenciales de WebDAV y S3 se guardan solo en este ordenador.

## Desarrollo

```sh
git clone https://github.com/Luziboo-Code/QuietNext.git
cd QuietNext
cargo build --release --bin QuietNext
```

```sh
scripts/check.sh
cargo test --bin QuietNext
cargo clippy --all-targets -- -D warnings
```

Más información en [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) y [CONTRIBUTING.md](CONTRIBUTING.md).

## Licencia

El código se publica bajo [MIT](LICENSE). El código, las fuentes y los iconos de terceros se listan en [THIRD_PARTY.md](THIRD_PARTY.md). Algunos iconos y recursos de marca quedan fuera de la licencia MIT; léelo antes de redistribuir.

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
