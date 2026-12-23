La próxima versión de Celdas abre los formularios de las macros, les da botones, teclas y horarios, entiende su lenguaje completo y habla 30 idiomas.

*The next release of Celdas opens the forms of macros, gives them buttons, keys and schedules, understands their whole language and speaks 30 languages.*

## Español

### Novedades

- **Libros grandes en segundo plano.** Un libro muy grande se abre sin parar la ventana, con un aviso que dice cuánto lleva y deja cancelar, y el guardado automático ya no interrumpe.
- **Más fluido con millones de celdas.** Seleccionar es inmediato, y Buscar, Reemplazar y los cálculos de la barra de estado usan todos los núcleos.
- **Libros nuevos.** Elige la fuente, el tamaño y el número de hojas con que empiezan, y el nombre que firma tus comentarios.
- **Barra de estado.** Muéstrala u ocúltala, y elige qué estadísticas de la selección enseña.
- **Rueda del ratón.** Ajusta su velocidad en la hoja, del 25 % al 300 %.
- **Deshacer.** De 10 a 500 niveles por libro (100 de serie).
- **Libros recientes.** Cuántos se recuerdan, y un botón para vaciar la lista.
- **Botones propios.** Con `CommandBars`, una macro añade botones y submenús a los menús del botón derecho de celdas, tablas, filas, columnas y pestañas de hoja.
- **Pestaña Complementos.** Las barras que crea una macro aparecen en su propia pestaña de la cinta, y desaparecen al cerrar el libro.
- **Teclas.** `Application.OnKey` ejecuta una macro con la tecla que elijas, o anula esa tecla en la hoja.
- **Horarios.** `Application.OnTime` ejecuta una macro a una hora. Espera si estás editando una celda o tienes un cuadro abierto.
- **Formularios (UserForms).** Los formularios de un libro de Excel se abren con sus listas, casillas, pestañas, imágenes y botones, y su código responde a lo que haces en ellos.
- **Macros que preguntan.** `MsgBox` e `InputBox` abren su cuadro y la macro sigue con lo que respondas. Antes se contestaban solos con el valor por defecto.
- **Elegir celdas y archivos.** `Application.InputBox` deja marcar un rango en la hoja, y los diálogos de abrir y guardar piden el archivo.
- **Detener macro.** Cada pregunta permite parar la macro y dejar el libro como estaba.
- **Variables que duran.** Las variables de módulo y `Static` conservan su valor entre macros y eventos.
- **Más avisos de cambio.** `Worksheet_Change` se ejecuta también al deshacer, rehacer e insertar o borrar filas, columnas y celdas.
- **Módulos de clase.** `New`, propiedades, eventos con `WithEvents`, interfaces con `Implements`, `For Each` sobre tus clases, y `Class_Initialize` y `Class_Terminate`.
- **Más lenguaje.** `Type`, `GoSub`, `On … GoTo`, números de línea, `Resume` y `Erl`, `LSet`, `RSet` y matrices con sus propios límites.
- **Funciones financieras y de texto.** `Pmt`, `Rate`, `IRR`, `NPV` y el resto, más `Filter`, `Switch`, `Partition`, `DatePart` y `CallByName`.
- **Fechas e importes con su formato.** Al escribirlos en una celda sin formato, la celda toma el formato de fecha o de moneda.
- **Filtros de fecha.** El menú de filtro de una columna de fechas ofrece hoy, esta semana, el mes pasado, el trimestre próximo, desde principio de año y otros periodos.
- **Macros que filtran por fecha e icono.** `AutoFilter` acepta los periodos de Excel, fechas por año, mes o día, e iconos de formato condicional. `AutoFilter.Filters` dice qué filtra cada columna.
- **Macros con archivos.** `Get`, `Put`, `Input #`, `Write #`, `Seek`, `Name` y el resto, con archivos de texto, binarios y de registros.
- **Eventos de otros objetos.** `WithEvents` recibe los eventos de la aplicación, de los libros y de las hojas.
- **Hojas entre libros.** Una macro puede copiar o mover una hoja a otro libro abierto, con sus formatos, tablas y nombres.
- **Tablas dinámicas desde macros.** Una macro las crea, coloca sus campos, filtra, ordena, actualiza y lee sus valores, con el código que graba Excel.
- **Tablas dinámicas con más opciones.** El menú de un campo ordena por un valor y quita su subtotal, y Diseño de informe repite las etiquetas. Se conserva al guardar.
- **Funciones de hoja en macros.** `Application.Match` y similares devuelven el error para `IsError`, y `Norm_Dist` y las demás con guion bajo funcionan.
- **12 idiomas nuevos.** Árabe, búlgaro, bosnio, danés, finés, hebreo, húngaro, indonesio, georgiano, noruego, sueco y chino tradicional. Se eligen en el selector de idioma.
- **Menos inglés en los que ya había.** Se completan cientos de textos en los demás idiomas. Las traducciones nuevas son borradores de IA sin revisión de hablantes nativos.
- **Iconos propios.** La cinta y los menús usan 269 dibujos hechos por Nodalia para la suite Office. Son piezas sólidas y redondeadas, siempre con la misma separación entre ellas, y cada pieza tiene el color de lo que representa.
- **Cada orden se reconoce.** Las órdenes de tablas dinámicas, gráficos, formato condicional, ventanas o validación tienen ahora un dibujo de varias piezas en lugar de un trazo de un solo color.
- **Los mismos en toda la suite.** Letra y Lámina dibujan sus iconos con el mismo juego.
- **Nítidos en claro y en oscuro.** Los bordes se ajustan a los píxeles de la pantalla, y una orden desactivada muestra el mismo dibujo en un solo tono.
- **Icono de la aplicación nuevo.** Blaise Pascal sigue siendo la cara de Celdas, ahora dibujado por Nodalia en el color de la app, delante de su hoja de cálculo. Las apps de Office comparten este trato, así que se reconocen juntas, y la cara se reconoce también a 16 píxeles.
- **Una sola barra en Windows.** La ventana ya no tiene una barra de título del sistema encima de la de Celdas. Minimizar, maximizar y cerrar están al final de la barra de Celdas, con el aspecto de Windows, y en Windows 11 al detenerse sobre maximizar salen los diseños de acoplamiento. La ventana se arrastra por la barra, se maximiza con doble clic y se redimensiona desde los bordes.

### Correcciones

- **`Range("A1") = 1` escribe en la celda.** También `Cells(1, 1) = 1`, `ActiveCell = 1` y `[A1] = 1`. Antes no hacían nada ni avisaban, así que una macro podía terminar con celdas sin rellenar.
- Asignar un valor a una propiedad de solo lectura da un error en vez de ignorarse.
- Los cuadros de texto y formas de un `.xlsx` conservan al guardar sus colores, alineación y márgenes.
- Un eje de gráfico con texto en su formato, como `0"°"`, ya no deja el gráfico dañado al guardar.
- Convertir a JSON un libro que ocuparía demasiado da un error en vez de cerrar el programa.
- `Address` escribe las filas y columnas enteras como `$3:$4` y `$B:$C`, igual que Excel.
- Los mensajes de una macro salen de uno en uno, con su icono y su título.
- Los argumentos pasan por referencia, como en Excel: un procedimiento puede cambiar la variable que recibe.
- Los enteros se desbordan con el error 6 y el redondeo es el bancario.
- Un error dentro del propio tratamiento de errores llega a quien llamó al procedimiento.
- El editor deja de marcar nombres válidos en estas construcciones.
- Guardar un `.xlsx` filtrado por fechas ya no pierde ese filtro.
- «(Seleccionar todo)» del menú de filtro aparece en tu idioma.

### Límites conocidos

- Una macro no puede ocultar ni mover las opciones propias de Celdas en un menú, solo añadir las suyas o apagar el menú entero.
- Los botones usan el icono de Celdas, no el número de icono de Excel.
- Las pestañas de cinta definidas dentro del archivo (`customUI`) no se leen todavía.
- El comportamiento se ha comprobado con pruebas propias, no comparándolo con Excel.
- No se pueden diseñar formularios en Celdas, solo usarlos y editar su código. Mientras uno está abierto no se puede editar el libro.
- El menú no tiene todavía el árbol de años, meses y días, ni el filtro por icono.
- Al llevar una hoja a otro libro, las fórmulas que leían las hojas que se quedan conservan su valor en vez de enlazarse.
- Desde una macro no se filtran todavía tablas dinámicas por los 10 mejores o por valor, ni se agrupan sus fechas.

## English

### What's new

- **Big workbooks in the background.** A very large workbook opens without stopping the window, with a message that says how long it has taken and lets you cancel, and AutoSave no longer interrupts.
- **Smoother with millions of cells.** Selecting is immediate, and Find, Replace and the status bar's figures use every core.
- **New workbooks.** Choose the font, the size and the number of sheets they start with, and the name that signs your comments.
- **Status bar.** Show or hide it, and choose which statistics of the selection it lists.
- **Mouse wheel.** Set its speed on the sheet, from 25 % to 300 %.
- **Undo.** From 10 to 500 levels per workbook (100 by default).
- **Recent workbooks.** How many are remembered, and a button to clear the list.
- **Buttons of their own.** With `CommandBars`, a macro adds buttons and submenus to the right-click menus of cells, tables, rows, columns and sheet tabs.
- **Add-ins tab.** The toolbars a macro makes appear in their own ribbon tab, and go when the workbook closes.
- **Keys.** `Application.OnKey` runs a macro with the key you choose, or turns that key off on the sheet.
- **Schedules.** `Application.OnTime` runs a macro at a time. It waits while you edit a cell or have a box open.
- **Forms (UserForms).** The forms of an Excel workbook open with their lists, boxes, tabs, pictures and buttons, and their code answers what you do in them.
- **Macros that ask.** `MsgBox` and `InputBox` open their box and the macro goes on with your answer. They used to answer themselves with the default.
- **Picking cells and files.** `Application.InputBox` lets you select a range on the sheet, and the open and save dialogs ask for the file.
- **Stop Macro.** Every question lets you stop the macro and leave the workbook as it was.
- **Variables that last.** Module and `Static` variables keep their value between macros and events.
- **More change events.** `Worksheet_Change` also runs on undo, redo and inserting or deleting rows, columns and cells.
- **Class modules.** `New`, properties, events with `WithEvents`, interfaces with `Implements`, `For Each` over your classes, and `Class_Initialize` and `Class_Terminate`.
- **More of the language.** `Type`, `GoSub`, `On … GoTo`, line numbers, `Resume` and `Erl`, `LSet`, `RSet` and arrays with their own bounds.
- **Financial and text functions.** `Pmt`, `Rate`, `IRR`, `NPV` and the rest, plus `Filter`, `Switch`, `Partition`, `DatePart` and `CallByName`.
- **Dates and amounts with their format.** Written into a cell without a format, they give it the date or currency one.
- **Date filters.** The filter menu of a column of dates offers today, this week, last month, next quarter, year to date and other periods.
- **Macros that filter by date and icon.** `AutoFilter` takes Excel's periods, dates by year, month or day, and conditional-format icons. `AutoFilter.Filters` tells what each column is filtered by.
- **Macros with files.** `Get`, `Put`, `Input #`, `Write #`, `Seek`, `Name` and the rest, with text, binary and record files.
- **Events from other objects.** `WithEvents` hears the application, the workbooks and the sheets.
- **Sheets between workbooks.** A macro can copy or move a sheet to another open workbook, with its formats, tables and names.
- **PivotTables from macros.** A macro creates them, places their fields, filters, sorts, refreshes and reads their values, with the code Excel records.
- **PivotTables with more options.** A field's menu sorts by a value and removes its subtotal, and Report Layout repeats labels. Saving keeps them.
- **Worksheet functions in macros.** `Application.Match` and the like give the error back for `IsError`, and `Norm_Dist` and the others with an underscore work.
- **12 new languages.** Arabic, Bulgarian, Bosnian, Danish, Finnish, Hebrew, Hungarian, Indonesian, Georgian, Norwegian, Swedish and Traditional Chinese, in the language switcher.
- **Less English in the existing ones.** Hundreds of missing strings are filled in. The new translations are AI drafts that no native speaker has reviewed.
- **Our own icons.** The ribbon and the menus use 269 drawings made by Nodalia for the Office suite. They are solid, rounded pieces with the same gap between them, and each piece has the colour of what it stands for.
- **Every command can be told apart.** The commands for pivot tables, charts, conditional formatting, windows and validation now have a drawing of several pieces instead of a one-colour line.
- **The same across the suite.** Letra and Lámina draw their icons from the same set.
- **Sharp in light and dark.** Edges are fitted to the pixels of the screen, and a disabled command shows the same drawing in a single tone.
- **A new app icon.** Blaise Pascal is still the face of Celdas, now drawn by Nodalia in the app's colour, in front of its spreadsheet. The Office apps share this treatment, so they are recognised together, and the face also reads at 16 pixels.
- **A single bar on Windows.** The window no longer has a system title bar above Celdas's own. Minimize, maximize and close sit at the end of Celdas's bar, drawn as Windows draws them, and on Windows 11 resting on maximize offers the snap layouts. Drag the window by the bar, double-click it to maximize, and resize from the edges.

### Fixes

- **`Range("A1") = 1` writes to the cell.** So do `Cells(1, 1) = 1`, `ActiveCell = 1` and `[A1] = 1`. They did nothing and gave no warning, so a macro could end with cells left unfilled.
- Giving a value to a read-only property is an error instead of being ignored.
- Text boxes and shapes of an `.xlsx` keep their colours, alignment and margins when you save.
- A chart axis with text in its format, such as `0"°"`, no longer leaves the chart damaged on save.
- Converting to JSON a workbook that would grow too large gives an error instead of closing the program.
- `Address` writes whole rows and columns as `$3:$4` and `$B:$C`, as Excel does.
- A macro's messages appear one at a time, with their icon and title.
- Arguments go by reference, as in Excel: a procedure can change the variable it receives.
- Integers overflow with error 6 and rounding is to even.
- An error inside an error handler reaches the caller of the procedure.
- The editor no longer marks valid names in these constructions.
- Saving an `.xlsx` filtered by dates no longer loses that filter.
- "(Select All)" in the filter menu appears in your language.

### Known limits

- A macro can't hide or move Celdas's own entries in a menu, only add its own or turn the whole menu off.
- Buttons use Celdas's icon, not Excel's icon number.
- Ribbon tabs defined inside the file (`customUI`) are not read yet.
- The behaviour is checked with our own tests, not compared with Excel.
- Forms can't be designed in Celdas, only used and their code edited. The workbook can't be edited while one is open.
- The behaviour was checked with our own tests, not against Excel.
- The menu does not have the tree of years, months and days yet, nor filtering by icon.
- When a sheet goes to another workbook, formulas that read the sheets left behind keep their value instead of linking to them.
- Macros can't yet filter PivotTables by top 10 or by value, nor group their dates.

## Descargas · Downloads

| Sistema · System | Archivo · File |
|---|---|
| macOS (Apple Silicon e Intel) | `celdas-X.Y.Z-macos-universal.dmg` |
| macOS · línea de comandos / CLI | `celdas-cli-X.Y.Z-macos-universal.zip` |
| Windows x64 | `celdas-X.Y.Z-windows-x64.msi` · `celdas-X.Y.Z-windows-x64-portable.zip` |
| Linux x86_64 · AppImage | `celdas-X.Y.Z-linux-x86_64.AppImage` |
| Debian, Ubuntu | `celdas-X.Y.Z-linux-x86_64.deb` |
| Fedora, openSUSE | `celdas-X.Y.Z-linux-x86_64.rpm` |
| Linux x86_64 · tar.gz | `celdas-X.Y.Z-linux-x86_64.tar.gz` |

- **AppImage:** `chmod +x celdas-X.Y.Z-linux-x86_64.AppImage` y ábrela · *then run it*.
- Sumas SHA-256 en `SHA256SUMS`, `SHA256SUMS-macos` y `SHA256SUMS-windows`.
