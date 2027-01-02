# Gentle Dot: todo lo que hay, qué falta y por dónde seguir

**En una frase:** Dot es la cara del orquestador. La persona habla con una sola conversación, y Dot reparte el trabajo, lo sigue, trae las preguntas y avisa cuando termina.

Esta rama tiene el prototipo completo. **Es material de referencia y no está lista para integrar:** parte de `5ea7622e`, una versión vieja, y choca con `main` en 18 archivos. El diseño detallado está en [la arquitectura](gentle-dot-arquitectura.md).

## Qué hay y en qué estado

| Pieza | Dónde | Estado |
|---|---|---|
| Conversación propia y rosa lateral, Windows | PR #2141 | Lista para revisar |
| Burbuja opcional, versión nueva | [rama aparte](https://github.com/Maicololiveras/gentle-shell-gpui/tree/feat/1815-dot-bubble) | Escrita, sin compilar ni probar |
| Burbuja, panel, bandeja y atajo global | `companion/` | Prototipo |
| Permisos y confirmaciones | `companion/permissions.rs`, `core/src/dot_permissions.rs` | Prototipo |
| Personalidad y verificación de cada turno | `pi-rpc/src/remote/gentle-dot-persona.ts` | Prototipo |
| Tarjetas de memoria en Engram | `companion/memory/`, `memory/client/dot_note.rs` | Prototipo; falta probar con Engram real |
| Seguimiento de sesiones | `core/src/dot_follow.rs`, `workspace/dot_assistant/follow.rs` | Prototipo; falta la prueba en vivo |
| Bots, asignaciones y horarios | `bots/dot.rs` | Prototipo |
| Conectores (correo, calendario, archivos) | `settings/pages/integrations/connectors.rs` | Prototipo; falta probar con cuentas reales |
| Teléfono y avisos | `server/src/hub/dot.rs`, `server/web/` | Prototipo; falta probar en un teléfono |
| Avatares y temas | `companion/avatar/`, [`.themedot`](themedot.md) | Prototipo |

## Qué se probó de punta a punta

El 2 de enero de 2027, en Windows, en una copia aislada con la versión del PR #2141. **No se usó el código de esta rama:** son las herramientas que Gentle Shell ya trae. Dot corrió con GPT-6.2 Sol y los pedidos se hicieron en lenguaje natural.

| Lo que se pidió | Resultado |
|---|---|
| Arreglar un test en un proyecto existente | Dot abrió el espacio de trabajo con un agente, le pasó la tarea, lo siguió y volvió a correr el test antes de avisar. 71 segundos |
| Crear un proyecto desde cero | Creó la carpeta con Git, abrió el agente y le encargó la herramienta |
| Que el agente pregunte antes de decidir | La pregunta llegó a Dot, el Command center marcó un pendiente, y la respuesta elegida llegó al agente, que la respetó |
| Dos trabajos a la vez en dos proyectos | Los dos terminaron; Dot revisó cada uno y avisó |
| Recordatorio a los 3 minutos | Sonó a tiempo, pero vive en memoria |
| Bot diario a las 9 | Quedó creado y programado. Todavía no corrió ninguna vez |
| Cerrar la app y el servidor, y volver a abrir | Volvieron los proyectos, los agentes, el bot programado y la conversación completa de Dot |
| Recuerdos de otros proyectos | No se probó: la memoria estaba apagada en esta copia. Dot lo dijo y no inventó |

## Cómo lo hace

```
Persona ──> Dot (conversación propia, espacio de trabajo oculto)
              │  gsd <carpeta> -p "tarea"        abre el espacio y el agente
              ▼
           Agente en su proyecto
              │  orchestrator_send_message       pregunta o resultado
              ▼
            Dot ──> comprueba el resultado ──> Persona
```

El Command center ve las mismas sesiones. Dot no tiene una lista aparte.

## Qué le falta a Gentle Shell para el orquestador

Según esa prueba, hecha sin el prototipo. La última columna dice qué hay ya en esta rama.

| Falta | Qué pasa hoy | Issue | En el prototipo |
|---|---|---|---|
| Crear una sesión y recibir su id | Dot usa el comando y después busca la sesión nueva en un archivo interno | #1517 | No |
| Consultar el estado de las sesiones | Dot lee archivos internos del servidor; se rompe si cambia el formato | #1735, relacionado | En parte: `core/src/dot_follow.rs`, con los estados del Command center |
| Herramienta para bots y horarios | Dot habló directo con el servidor local | sin issue encontrado | Sí: `bots/dot.rs` |
| Hora local de los bots en Windows | El servidor usa UTC (`crates/server/src/activations.rs`); Dot compensó la diferencia a mano | sin issue encontrado | No. Dot consulta antes el reloj del servidor |
| Resultado del bot de vuelta en el chat | Queda solo en la asignación del bot | #1181 | No |
| Recordatorios que sobrevivan a un cierre | No existen | sin issue encontrado | En parte: guarda la fecha, pero no garantiza el aviso |
| Quedarse en Dot al abrir un agente | La app salta a la pestaña nueva; solo el Command center lo evita | sin issue encontrado | No |
| Archivar los chats que abrió el orquestador | Se acumulan | #1784 | No |
| Manos libres y respuesta hablada | Hay dictado con botón; no hay palabra de activación | #1432, #1459 | En parte: dictado y lectura de la última respuesta |

## Qué falta para terminar el concepto

1. **Definir los tres modos de trabajo** que se activan según la tarea. La idea es de Maik y todavía no está escrita. La arquitectura describe tres formas de mostrar la ventana y dos tipos de conversación, pero ninguna se activa según la tarea.
2. **Decidir el reparto.** Propuesta: el orquestador y sus herramientas viven en el Command center. Dot los usa y aporta la conversación fija, la memoria y la voz. Así no hay dos orquestadores.
3. **Abrir proyectos desde Dot con una herramienta propia.** El prototipo solo manda trabajo a sesiones que ya existen.
4. **Llevar las preguntas de cada sesión a Dot** y devolver solo la respuesta que elija la persona. Hoy el prototipo lleva a la pregunta original.
5. **Activación por voz**, al estilo de «hey, Google». No hay nada hecho.
6. **Una revisión independiente.** El prototipo nunca la tuvo completa.

## Por dónde empezar

1. El issue #1517: crear una sesión y devolver su id.
2. Una herramienta de estado, de solo lectura, con los mismos datos del Command center.
3. Un agente orquestador en el Command center que use esas dos y solo maneje a otros agentes.
4. Bots, horarios y recordatorios.
5. Memoria, conectores, teléfono y voz, cada uno en su propio PR.

Conviene tomar de esta rama pieza por pieza y adaptarla a `main`, en lugar de intentar integrarla entera. Las más fáciles de separar son `dot_follow.rs`, `dot_permissions.rs` y `bots/dot.rs`.
