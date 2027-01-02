# Gentle Dot: qué debe ser

**Dot es un asistente personal dentro de Gentle Shell.** La persona le encarga algo en una sola conversación. Dot decide a quién dárselo, lo sigue, trae las preguntas y avisa cuando comprobó que está resuelto.

Este documento reúne **lo que Maik pensó para Dot, esté hecho o no**. Lo que ya funciona y los errores están en [qué hay y qué falta](gentle-dot-estado.md). El diseño del prototipo está en la [arquitectura](gentle-dot-arquitectura.md).

✅ funciona en el prototipo · 🟡 una parte · ⚪ falta

## Un día con Dot

1. **Al abrir la app**, Dot saluda por el nombre elegido y cuenta qué quedó pendiente, qué se cerró y qué necesita una decisión.
2. **La persona pide algo:** «arreglá los tests de este proyecto» o «creá un proyecto nuevo para esto».
3. **Dot abre el proyecto**, o lo crea desde cero, arranca un agente y le pasa el trabajo. Puede llevar varios a la vez.
4. **Lo sigue sin gastar tokens**, con los estados que ya tiene el Command center.
5. **Si un agente pregunta algo**, Dot la responde o le lleva la pregunta original a la persona, según el [modo](#los-tres-modos-de-trabajo). En la PC o en el teléfono, le devuelve al agente la respuesta elegida.
6. **Cuando termina**, Dot comprueba el resultado y recién ahí avisa.
7. **Lo que vale la pena recordar** queda en una tarjeta de memoria.

## Cómo debe comportarse

| Debe | Detalle | Estado |
|---|---|---|
| Tener su propia conversación | Se abre desde la rosa, con su espacio y su sesión. No hay que convertir otro chat en Dot | ✅ |
| Ser proactivo | Saluda, informa y avisa sin que le pregunten | 🟡 Saluda al abrir. No avisa en el chat al terminar un trabajo |
| Crear y abrir proyectos | Con un agente y el trabajo ya encargado | 🟡 Gentle Shell ya lo permite con el comando `gsd`; el prototipo solo usa sesiones abiertas |
| Seguir lo que encarga | Trabajos, bots y sesiones. Usa un modelo solo cuando hace falta pensar | 🟡 Lee los estados; falta un registro que sobreviva a cerrar la app |
| Llevar y traer preguntas | Un buzón de ida y vuelta con cada sesión, con confirmación de entrega | 🟡 Lleva a la pregunta. El buzón se probó solo como algo temporal |
| Decidir solo lo que le toca | Un aviso no aprueba nada. Quién responde depende del [modo](#los-tres-modos-de-trabajo) | 🟡 Hoy siempre responde la persona |
| Recordar | Identidad, preferencias, decisiones y trabajos, en tarjetas de Engram | ✅ |
| Manejar bots y horarios | Crearlos, darles trabajo y programarlos | ✅ |
| Usar correo, calendario y archivos | Con permiso en cada uso, y siguiendo hilos pendientes | 🟡 |
| Estar en el teléfono | La misma conversación, con avisos aunque la app esté cerrada y sin mostrar el texto en la pantalla bloqueada | 🟡 |
| Estar a mano | Burbuja discreta, chat flotante, atajo y avatar propio | 🟡 |
| Hablar y escuchar | Decir «hey Dot» y conversar por voz | ⚪ Hay dictado con botón y lectura en voz alta |
| Ver la pantalla y ayudar en ella | En la PC y en el teléfono, con permiso | ⚪ |

## El primer día

La primera vez, Dot se presenta y conoce a la persona. El código está en la rama, pero la app todavía no lo usa.

1. Pregunta **cómo quiere que la llame**.
2. **Pide permiso** antes de leer lo guardado en Engram. Sin permiso, no lee nada.
3. Busca decisiones y convenciones de los proyectos indexados, y pregunta **qué más debe tener en cuenta**.
4. Las separa en tarjetas, cada una con su origen.
5. Muestra un resumen y pregunta **si está bien o si hay que cambiar algo**.

Después se corrige hablando: «eso ya no lo hacemos así», «acordate de esto para todos mis proyectos», «esto solo aplica a este proyecto», «olvidá esa preferencia», «desde ahora llamame de otra manera».

## Los tres modos de trabajo

Los definió Maik. Usan los modos de permisos que Gentle Shell ya tiene. El cambio automático entre ellos todavía no está construido.

| Modo | Cuándo | Qué hace Dot | Permisos en Gentle Shell |
|---|---|---|---|
| **Encargate** | **Es el de siempre** | Lleva un proyecto o trabajo de principio a fin, con todo lo que sabe de la persona | Super YOLO |
| **Necesito tu decisión** | En medio de un encargo aparece algo que sí o sí decide la persona | Se detiene, pregunta y, con la respuesta, **vuelve a Encargate** | Normal, hasta la respuesta |
| **Entre los dos** | «Vamos a planear algo», «vamos a trabajar en esto juntos» | Trabaja con la persona y consulta a cada paso | Normal |

```mermaid
stateDiagram-v2
  [*] --> Encargate
  Encargate --> Decision: algo que decide la persona
  Decision --> Encargate: la persona respondió
  Encargate --> Juntos: «vamos a planear…»
  Juntos --> Encargate: «encargate»
  state "Encargate · Super YOLO" as Encargate
  state "Necesito tu decisión · Normal" as Decision
  state "Entre los dos · Normal" as Juntos
```

**Lo que hace posible «Encargate» es el contexto.** Dot decide como lo haría la persona porque conoce sus decisiones, convenciones y proyectos. Por eso la memoria y el primer día van antes o junto con este modo.

**Qué ya existe:** el modo de una sesión se cambia en vivo (`set_permission_mode`), y en Super YOLO las preguntas del agente igual le llegan a la persona.

**Qué falta:**

- Que Gentle abra sus sesiones en el modo que corresponde. Hoy usa el modo por defecto de la persona.
- Que cambie a Normal para preguntar y después vuelva.
- Que reconozca cuándo la persona quiere trabajar a la par.

**Propuesto, a confirmar. Siempre decide la persona:** borrar algo irrecuperable, usar o cambiar credenciales, gastar dinero, y publicar o integrar algo que no pidió. Es la misma lista que Gentle ya consulta, pero ahí es una instrucción, no un bloqueo. Importa porque Super YOLO no pide permisos: la app frena rutas privadas y comandos catastróficos, pero su documentación avisa que en Claude un push forzado puede pasar.

## Cómo encaja con Gentle

El [PR #2184](https://github.com/Gentleman-Programming/gentle-shell-gpui/pull/2184) agrega **Gentle**, un agente del Command center que maneja las demás sesiones. **Es el orquestador que este plan pedía**, así que Dot no debe construir otro. Esta comparación sale de leer su código y de [probarlo en Windows](#gentle-probado-en-windows) el 2 de enero de 2027.

| Lo que pedía el plan | En Gentle | Qué puede aportar Dot |
|---|---|---|
| Crear sesiones y darles trabajo | ✅ También en otras máquinas | Nada |
| Seguirlas sin gastar tokens | ✅ El servidor le avisa cuando una termina, pregunta o falla | Nada |
| Recordar lo que debe | ✅ Notas propias en `notes.md` | Nada para los encargos |
| Una sola conversación, también en el teléfono | ✅ | Avisos genéricos con la app cerrada, sin confirmar en un teléfono |
| Conocer a la persona | 🟡 Solo lo que anote | **El primer día y las tarjetas de Engram**, que sirven en todos los proyectos |
| Bots y horarios | ⚪ No tiene herramientas para eso: propuso una tarea de Windows | **`bots/dot.rs`** |
| Correo, calendario y archivos | ⚪ Sin un permiso propio por uso | **Conectores y permisos por acción** |
| Estar a mano con la app minimizada | ⚪ Vive dentro de la app | **Burbuja, bandeja y atajo global** |
| Hablar | 🟡 Manos libres en Mac y en el teléfono | **Lectura en voz alta en Windows** (`speech.rs`); falta la palabra de activación |

**Una diferencia:** Gentle responde por su cuenta las preguntas de las sesiones que abrió, salvo lo delicado. Eso ya se parece a [Encargate](#los-tres-modos-de-trabajo). Faltan el cambio de modo y el contexto de la persona.

### Gentle, probado en Windows

Compilado de `bde8489c` y abierto con un perfil aislado, con GPT-6.2 Sol.

| Pedido | Resultado |
|---|---|
| Dos trabajos a la vez en dos proyectos | ✅ Arregló un test con su commit y creó una herramienta con 3 pruebas. Menos de 2 minutos |
| Que una sesión pregunte y elija la persona | ✅ Mostró la pregunta, esperó y pasó la respuesta |
| Cerrar una sesión abierta por la persona | ✅ El servidor lo rechazó, y Gentle lo explicó |
| Dejar abierta una sesión al terminar | ✅ |
| Cerrar la app y el servidor, y volver a abrir | ✅ Volvieron las sesiones y recordó cómo había quedado todo |
| Recordatorio en 2 minutos | 🟡 Avisó a tiempo, con un proceso en segundo plano. No se probó cerrando la app |
| Bot diario | ⚪ No conoce los bots de la app. Propuso una tarea de Windows y pidió permiso; se rechazó |
| Leer el correo | ⚪ Dijo que no tiene acceso |
| Hablar | ⚪ El manos libres de la PC es solo para Mac |

Detalles menores: las sesiones que abre llevan de título el comienzo del mensaje, así que dos del mismo pedido se ven iguales («El usuario pidió: «en M:\D…»). A veces intenta usar sus herramientas desde un script, falla y lo repite bien, pero en el chat queda un «Failed».

No se probó: otra computadora, el teléfono ni una conversación larga.

## Arquitectura a la que debe llegar

```mermaid
flowchart TD
  Persona[Persona] <--> Caras[App, burbuja, teléfono o voz]
  Caras <--> Gentle[Gentle: una sola conversación]
  Gentle -->|abre, sigue y cierra| Agentes[Agentes en cada proyecto]
  Agentes -->|terminó, pregunta o falló| Gentle
  Gentle <--> Notas[(Notas de encargos)]
  Gentle <-->|lo que aporta Dot| Tarjetas[(Tarjetas en Engram)]
  Gentle -->|lo que aporta Dot| Permisos[Permisos por acción]
  Permisos --> Conectores[Correo, calendario, archivos]
  Permisos --> Bots[Bots y horarios]
```

**La propuesta:** un solo asistente. Gentle es el motor, y las piezas de Dot se le suman de a una. Si conviene que Dot siga como conversación aparte lo deciden Alan y Maik.

## Reglas que no cambian

- Un encargo enviado no es un encargo cumplido.
- Memoria y delegación son dos permisos separados, apagados de inicio.
- Cada acción de Dot se puede poner en preguntar, permitir o denegar. Hoy los conectores preguntan siempre.
- Si la app no puede comprobar que el chat es el de Dot, no usa otro en su lugar.
- La burbuja no muestra títulos ni mensajes. Eso es presentación: **no decide permisos**.
- Dot no cambia cómo arranca Gentle Shell para quien no lo usa.

## Orden propuesto

| Paso | Qué se suma | Punto de partida |
|---|---|---|
| 1 | Memoria de la persona y primer día | `companion/memory/`, `memory/client/onboarding.rs` |
| 2 | Los tres modos de trabajo | `coordinator.mjs`, `host/coordinator.rs` y `set_permission_mode` |
| 3 | Bots y horarios | `bots/dot.rs` |
| 4 | Conectores con permiso por uso | `dot_permissions.rs`, `companion/actions.rs` |
| 5 | Burbuja, bandeja y atajo | `companion/native/`, [rama de la burbuja](https://github.com/Maicololiveras/gentle-shell-gpui/tree/feat/1815-dot-bubble) |
| 6 | Avisos del teléfono con la app cerrada | `server/src/hub/dot.rs` |
| 7 | Voz en Windows, «hey Dot» y ayuda en pantalla | `chat_window/speech.rs`; lo demás falta |

Cada paso va en su propio PR, con sus permisos revisados aparte.

## Decisiones abiertas

1. **Qué decide siempre la persona:** confirmar la lista propuesta en los modos.
1. **Conectores en «Encargate»:** si siguen pidiendo permiso en cada uso, como en el prototipo, o si Super YOLO también los cubre.
1. **Un asistente o dos:** si Dot se une a Gentle o queda como conversación aparte (PR #2141).
