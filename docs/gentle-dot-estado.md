# Gentle Dot: qué es, qué hay, qué se incorpora y qué falta

**Dot es la mano derecha de quien usa Gentle Shell.** La persona habla con una sola conversación, desde la PC o el teléfono. Dot reparte el trabajo entre las sesiones, lo sigue, trae las preguntas y avisa cuando está resuelto.

> La regla de Dot: un encargo no está cumplido porque lo haya enviado, sino porque verificó el resultado y lo comunicó.

Esta rama reúne todo el prototipo. **Es material para tomar piezas, no para integrar entera:** parte de `5ea7622e`, una versión vieja, y choca con `main` en 18 archivos.

- [Video de demostración, 2:15](https://github.com/Maicololiveras/gentle-shell-gpui/blob/assets/1815-dot/gentle-dot-demo.mp4), con datos simulados. Muestra «Convert this session to Gentle Dot», una opción que después se quitó.
- [Arquitectura detallada](gentle-dot-arquitectura.md), con diagramas.

## Por qué y para qué

| Problema | Qué resuelve Dot |
|---|---|
| Hay muchas sesiones abiertas y hay que mirarlas una por una | Una sola conversación que sabe cómo va cada una |
| Una sesión se queda esperando una respuesta y nadie se entera | Dot avisa y lleva a la pregunta, también en el teléfono |
| Se delega algo y hay que volver a preguntar cómo va | Dot lo sigue hasta que termina o se bloquea |
| Las decisiones se repiten en cada proyecto | Las recuerda con tarjetas de memoria en Engram |
| Seguir el trabajo con otro agente gasta tokens | El seguimiento usa los estados del Command center, sin modelo |

## Cómo se reparte

Tres responsabilidades separadas, para no duplicar sistemas:

- **Engram:** lo que Dot sabe de la persona.
- **Registro de encargos:** lo que Dot le debe a la persona.
- **Command center:** lo que está pasando ahora.

```
Persona (PC, burbuja o teléfono)
   │
   ▼
  Dot ──── consulta ───> Engram (tarjetas y notas autorizadas)
   │  └─── sigue ──────> Command center (estados, sin gastar tokens)
   │
   ├── encarga ───> sesiones y agentes en cada proyecto
   ├── programa ──> bots y horarios del servidor
   └── usa ───────> conectores: correo, calendario, archivos
   ▲
   └── preguntas y resultados, que Dot comprueba antes de avisar
```

## Qué hay

✅ funciona · 🟡 parcial · ⚪ sin conectar o sin probar. Salvo que se aclare, probado en Windows el 2 de enero de 2027 con esta rama, en una copia aislada.

Las rutas parten de `crates/app/src/features/`, salvo que digan otra cosa.

| Pieza | Para qué | Cómo está hecha | Estado |
|---|---|---|---|
| Conversación propia | Hablar siempre con el mismo Dot | Espacio de trabajo oculto y huella de la sesión: `workspace/dot_assistant.rs` | 🟡 Funciona y vuelve al reabrir. Se rompe si se reinicia antes del primer mensaje ([error 2](#errores-encontrados)). Para integrar, usar el PR #2141 |
| Burbuja y chat flotante | Tener a Dot a mano sin abrir la app | Segunda ventana que usa el mismo editor: `companion/` | 🟡 Burbuja, chat, «Both windows» y «Bubble only» funcionan. En un perfil nuevo, el chat no abrió hasta reiniciar la app |
| Panel de actividad | Ver el estado sin mostrar el contenido | `companion/inventory.rs` | ✅ Funciona y no muestra contenido |
| Bandeja y atajo global | Abrir a Dot desde cualquier lado | `companion/native/` | 🟡 Revisado a mano en Windows antes, no en esta prueba. En Linux y macOS, solo pruebas automáticas |
| Saludo al iniciar | Contar qué quedó pendiente | `workspace/dot_assistant/startup.rs` | ✅ Aparece al abrir |
| Mensajes entre sesiones | Delegar y preguntar | `companion/actions.rs`, con confirmación | 🟡 Encargó un arreglo y quedó bien, con dos permisos. No abre proyectos. Tras reabrir la app, no ve una sesión hasta que alguien la abre |
| Seguimiento | Avisar si una sesión termina, falla o necesita algo | `core/src/dot_follow.rs`, `workspace/dot_assistant/follow.rs` | 🟡 Detecta que una sesión pregunta. No avisó en el chat al terminar |
| Preguntas pendientes | Ir directo a la pregunta original | `workspace/dot_assistant/follow.rs` | ✅ Aparece «Review pending question» bajo la rosa y lleva a la pregunta |
| Bots y horarios | Trabajo que se repite | `bots/dot.rs`, `bots/dot_roster.rs` | 🟡 Creó un bot, lo programó a diario y su primera corrida salió bien, solo con el modo discreto apagado ([error 1](#errores-encontrados)). No se esperó a la hora programada |
| Conectores | Correo, calendario, archivos, Teams y Slack | Servidores MCP y permiso en el navegador: `settings/pages/integrations/connectors.rs` | 🟡 Registrar un MCP desde la app funciona. Usarlo desde Dot, solo con el modo discreto apagado ([error 1](#errores-encontrados)). Maik usó el correo con su cuenta en una versión anterior; no se repitió |
| Permisos | Que nada se haga sin permiso | Preguntar, permitir o denegar por acción: `core/src/dot_permissions.rs` | 🟡 Las confirmaciones aparecen, y Dot no arranca si alguien modificó su extensión. Falta una revisión independiente |
| Tarjetas de memoria | Recordar decisiones, preferencias y tareas | Proyecto `gentle-dot` en Engram: `companion/memory/dot_memory.rs` | ✅ Guardó y recordó en un Engram real y aislado, también al cambiar de modelo |
| Notas, objetivos y recordatorios | Lo que no hay que olvidar | `companion/memory.rs` | 🟡 Pruebas automáticas. Compartir notas depende del [error 1](#errores-encontrados); el aviso no está garantizado |
| Teléfono | El mismo chat fuera de la PC | La app web del servidor: `server/src/hub/dot.rs`, `server/web/` | 🟡 Maik usó el chat desde un teléfono real. Faltan los avisos con la app cerrada |
| Personalidad | Respuestas cortas y menos contexto | Extensión de Pi: `pi-rpc/src/remote/gentle-dot-persona.ts` | ✅ 54 de 54 pruebas de la extensión |
| Avatares | Personalizar a Dot | Cuatro flores incluidas y paquetes [`.themedot`](themedot.md) | ✅ Vista previa probada; aplicar uno se revisó antes |
| Leer en voz alta | Escuchar la última respuesta | Ctrl+Shift+U en el chat flotante: `companion/chat_window/speech.rs` | 🟡 Solo Windows; no se repitió en esta prueba |
| Primer día | Pedir permiso, elegir apodo y sacar tarjetas de lo ya guardado en Engram | `companion/first_day.rs`, `memory/client/onboarding.rs`, `workspace/dot_assistant/briefing.rs` | ⚪ Sin conectar: el código está, pero la app no lo usa |
| Burbuja nueva, opcional | La segunda etapa, sobre el PR #2141 | [Rama aparte](https://github.com/Maicololiveras/gentle-shell-gpui/tree/feat/1815-dot-bubble) | ⚪ Escrita; sin compilar ni probar |

### Proveedores y MCP

| Qué | Resultado |
|---|---|
| OpenAI Codex | ✅ Responde en Dot con la sesión ya iniciada |
| Gemini, por Antigravity | ✅ Responde en Dot con el paquete `@estebanforge/pi-antigravity-bridge` |
| Claude, por Antigravity | ✅ Responde en Dot con el mismo paquete |
| Claude Code | 🟡 Responde en la terminal; su sesión no aparece como modelo para el chat |
| MCP sin cuenta (Context7, DeepWiki) | 🟡 Context7 conecta. Dot consultó DeepWiki, solo con el modo discreto apagado |
| MCP con cuenta (Gmail, Outlook, Calendar, Drive, OneDrive, Teams, Slack) | 🟡 La configuración está. No había ninguna cuenta conectada para probarlos ahora |

## Errores encontrados

**1. El modo discreto bloquea los conectores y los bots.** Al quitar el interruptor de «Presentation mode», el valor quedó siempre encendido: `private: true` en `companion/mod.rs`, función `install`. Ese modo debía ocultar los nombres en la burbuja, pero también corta MCP, bots y notas compartidas. Con un MCP, Dot responde «could not authorize this call».

- **Comprobado:** en una compilación de prueba con `private: false`, Dot usó el MCP y los bots, siempre pidiendo permiso. Ese cambio no está en esta rama.
- **Arreglo propuesto:** separar las dos cosas: la burbuja siempre discreta y los permisos por su lado. Necesita una revisión cuidadosa: los interruptores de memoria y delegación del chat propio hoy se aplican solo con el modo encendido (`persona::origin`).

**2. Reiniciar a Dot antes del primer mensaje lo deja sin permisos para siempre.** Pasó al registrar un MCP en un perfil nuevo. Pi creó otra conversación en la misma ruta: el nombre del archivo tiene un id y su contenido, otro. `persona::matches_session` los compara y no coinciden.

- **Efecto:** no hay memoria ni MCP. Dot contestó «Anotado» a una tarjeta que no guardó.
- **Arreglo propuesto:** no reanudar un archivo que todavía no existe, y avisar en el chat cuando Dot no está verificado.

**3. El chat flotante no abre en un perfil nuevo** hasta reiniciar la app. Puede ser el caso que corrige el PR #2141, donde la app no se entera del primer archivo. No se confirmó.

**4. Dot solo recuerda el último intercambio.** Es a propósito, para gastar menos, pero con «intentalo otra vez» ya perdió el hilo.

## Qué se probó en uso real

**Con el prototipo, 28 y 29 de diciembre de 2026:**

- Hablar con Dot desde el teléfono y cambiar de sesión. Falta el botón para grabar audio.
- Abrir una sesión nueva en otro proyecto, encargarle una revisión y traer el resumen.
- Pasar preguntas de otra sesión al teléfono y devolver la respuesta elegida, con un buzón temporal de 8 horas que no es parte del código.
- Seguir un trabajo largo y avisar al terminar sin que nadie preguntara.
- Correo, con la cuenta de Maik. Lo cuenta él; no se repitió para este documento.

**Con lo que Gentle Shell ya trae, sin este código, el 2 de enero de 2027** (Windows, versión del PR #2141):

| Pedido | Resultado |
|---|---|
| Arreglar un test en un proyecto | Abrió el espacio con un agente, lo siguió y repitió el test. 71 segundos |
| Crear un proyecto desde cero | Creó la carpeta con Git, abrió el agente y le pasó la tarea |
| Que el agente pregunte antes de decidir | La pregunta llegó a Dot y el agente respetó la respuesta |
| Dos trabajos a la vez | Los dos terminaron; Dot revisó cada uno |
| Bot diario | Quedó creado y programado, hablando directo con el servidor |
| Cerrar todo y volver a abrir | Volvieron los proyectos, los agentes, el bot y la conversación |

## Qué conviene incorporar

| Qué | Por qué | Cómo | Issue |
|---|---|---|---|
| Crear una sesión y recibir su id | Hoy Dot abre el proyecto con `gsd <carpeta> -p "tarea"` y después busca la sesión en un archivo interno | Herramienta para agentes | #1517 |
| Consultar estados | Leer archivos internos se rompe si cambia el formato | Herramienta de solo lectura con los datos del Command center; `dot_follow.rs` ya los interpreta | #1735, relacionado |
| Bots y horarios desde un agente | El servidor ya lo hace, pero no hay herramienta | Tomar `bots/dot.rs` | — |
| Resultado del bot en el chat | Queda solo en su asignación | Avisar a la sesión que lo pidió | #1181 |
| Registro de encargos | Dot tiene que retomar lo que debe después de un reinicio | Guardar encargo, sesión y estado, sin el texto | — |
| Hora local en Windows | Los horarios de los bots usan UTC | Corregir `crates/server/src/activations.rs` | — |
| Quedarse en Dot | Al abrir un agente, la app salta a la pestaña nueva | Lo mismo que ya hace el Command center | — |
| Tarjetas de memoria | No repetir decisiones en cada proyecto | Tomar `companion/memory/` y apagarlas de inicio | — |
| Ordenar los chats terminados | Se acumulan | Archivarlos y restaurarlos | #1784 |

## Qué falta para terminar el concepto

1. **Los tres modos de trabajo**, que se activan según la tarea. Maik los tiene pensados y los va a agregar acá.
2. **Modo en vivo:** decir «hey Dot», que aparezca la burbuja, conversar por voz y que responda hablando. Hoy hay dictado con botón y lectura en voz alta. Ver #1432 y #1459.
3. **Ver la pantalla y ayudar en ella**, en la PC y en el teléfono. En la PC hay una base con la herramienta de pantalla; en el teléfono no hay nada.
4. **Responder las preguntas desde Dot.** Hoy lleva a la pregunta original. La respuesta siempre la elige la persona.
5. **Avisar en el chat cuando un encargo termina**, y que los encargos y recordatorios sobrevivan a cerrar la app o reiniciar la PC.
6. **Conectar el primer día** y probarlo.
7. **Avisos con la app del teléfono cerrada**, y el botón de audio.
8. **Corregir los [errores encontrados](#errores-encontrados)**, empezando por el 1 y el 2.
9. **Una revisión independiente de seguridad.** Nunca se completó.

## Propuesta para construirlo

**El orquestador y sus herramientas viven en el Command center.** Dot los usa y aporta la conversación fija, la memoria, la voz y el teléfono. Así no hay dos orquestadores.

1. Crear sesiones y devolver su id (#1517), más la consulta de estados.
2. Un agente en el Command center que solo maneja a otros agentes con esas dos herramientas.
3. Registro de encargos y seguimiento.
4. Bots, horarios y recordatorios.
5. Dot encima: memoria, conectores, teléfono y voz, cada uno en su PR.

Las piezas más fáciles de separar son `dot_follow.rs`, `dot_permissions.rs` y `bots/dot.rs`.

## Cómo probarlo

Compilar esta rama como explica [la guía de desarrollo](development.md) y abrirla en una [instancia aislada](development.md#isolated-testing). Dot aparece arriba de los proyectos. La burbuja se enciende en **Configuration → General → Gentle Dot**. La memoria y la delegación empiezan apagadas y se habilitan en los permisos de Dot.
