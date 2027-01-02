---
title: Gentle Dot dentro de Gentle Shell GPUI
status: draft
sources:
  - crates/app/src/features/companion/
  - crates/app/src/features/workspace/dot_assistant.rs
  - crates/app/src/features/session/dot.rs
  - crates/pi-rpc/src/remote/gentle-dot-persona.ts
  - crates/server/src/hub/dot.rs
---

# Gentle Dot dentro de Gentle Shell GPUI

**Gentle Dot es un asistente integrado en Gentle Shell, no una aplicación independiente.** La burbuja, el panel principal y el teléfono son distintas formas de acceder a una conversación. Abrir otra vista no requiere duplicar el agente. La sesión dedicada de Dot sí tiene identidad propia, separada del proyecto seleccionado.

**Alcance:** describe el prototipo de esta rama, basado en `5ea7622`, y separa el código presente de las propuestas. No describe una versión publicada. Lo que Dot debe llegar a ser está en el [plan](gentle-dot-plan.md); lo probado y los errores, en [qué hay y qué falta](gentle-dot-estado.md).

## 1. Mapa del sistema

```mermaid
flowchart TB
  subgraph desktop[Gentle Shell GPUI · escritorio]
    Sidebar[Acceso desde la barra lateral]
    Bubble[Burbuja y panel de actividad]
    Chat[Chat flotante]
    Workspace[Workspace de Dot]
    View[SessionView]
    Policy[Identidad y permisos de Desktop]
    Local[Notas, objetivos y recordatorios locales]
    Sidebar -->|Abre el asistente| Workspace
    Bubble -->|Abre el destino elegido| Chat
    Workspace -->|Crea o recupera| View
    Chat -->|Reutiliza la conversación| View
    Policy -->|Consulta información autorizada| Local
  end
  subgraph host[Servidor y ejecución]
    Server[Gentle Shell Server]
    Pi[Pi en modo RPC]
    Extension[Extensión gentle-dot-persona]
    Server -->|Mantiene la sesión servida| Pi
    Pi -->|Ejecuta los hooks del turno| Extension
  end
  View <-->|Enlace a la sesión servida| Server
  Extension <-->|Verifica el turno y solicita acciones| Policy
  Policy -->|Acciones permitidas| Bots[Bots y sesiones de destino]
  Policy -->|Consulta memoria del proyecto| Engram[(Engram: gentle-dot)]
  Pi <-->|Contexto y respuesta| Model[Proveedor y modelo]
  Pi -->|Llamadas autorizadas| MCP[Conectores y herramientas MCP]
  Phone[PWA emparejada] <-->|HTTPS| Server
  Server -->|Web Push| Phone
```

El diagrama representa el camino del asistente dedicado con sesión servida. Una conversación existente fijada a Dot conserva su enlace original. La PWA usa el servidor, no una conexión directa a la ventana flotante.

| Componente | Qué controla | Qué no controla |
|---|---|---|
| `companion` | Ventanas, avatar, posición y actividad | Propiedad de los agentes |
| `Workspace` | Identidad, selección y recuperación del asistente | Ejecución del modelo |
| `SessionView` | Conversación visible, editor, borrador y acciones del turno | Persistencia independiente de un segundo chat |
| `gentle-core` | Reglas de presentación y consentimiento | Lanzamiento de procesos |
| `pi-rpc` y servidor | Enlaces, procesos RPC y sesiones servidas | Permiso implícito para actuar sobre otras sesiones |
| Pi y extensión Dot | Contexto del modelo, personalidad y herramientas | Concederse permisos por instrucción del usuario |
| Engram | Memoria del proyecto autorizada | Sustituir el historial de la conversación |

## 2. Dos maneras de usar Dot

| Decisión | Asistente dedicado | Conversación convertida a Dot |
|---|---|---|
| Origen | Workspace propio bajo los datos de la aplicación | Una sesión que ya existe |
| Identidad | Ruta de `dot-workspace` y conversación verificada | Panel, generación de conversación y, si corresponde, máquina y sesión remotas |
| Backend | Local en esta computadora | Conserva el backend original |
| Contexto | Ventana reducida cuando Desktop confirma el modo dedicado | Contexto habitual mientras se mantenga la verificación correspondiente |
| Memoria de tareas de Dot | Disponible bajo las condiciones de la extensión | No se activa automáticamente al convertir el chat |
| Al cerrar la vista | La sesión servida puede continuar | El editor y su borrador vuelven al panel original |

### Asistente dedicado

La barra lateral abre Dot en el panel principal aunque la ventana flotante esté desactivada. El asistente usa su propia carpeta `dot-workspace`, no el directorio del proyecto seleccionado. Un nombre como `gentle-dot` no es prueba de identidad. La recuperación compara la conversación con un marcador y una huella del backend y del archivo correspondiente.

En [dot_assistant.rs](../crates/app/src/features/workspace/dot_assistant.rs), los puntos de entrada son `is_dot_workspace`, `fingerprint`, `dot_recovery`, `open_dot_assistant`, `open_dot_in` y `save_dot_assistants`. [startup.rs](../crates/app/src/features/workspace/dot_assistant/startup.rs) separa la elección inicial del asistente de la confirmación del proveedor y del saludo local.

### Conversación fijada

**La opción de convertir una sesión en Dot se quitó de la app.** El mecanismo queda en el código y en sus pruebas. Fija un destino concreto. Cambiar de pestaña no redirige la burbuja. La ventana flotante presenta el editor existente; no monta dos copias simultáneas. Si el destino desaparece o se reemplaza, la interfaz no debe escoger otro por coincidencia de título.

En [session/dot.rs](../crates/app/src/features/session/dot.rs), `DotChat`, `DotTarget`, `dot_chat`, `matches_chat` y `dot_chat_reattaching` vinculan los controles con la conversación correcta.

## 3. Interfaz nativa y personalización

[companion/mod.rs](../crates/app/src/features/companion/mod.rs) administra la segunda superficie mediante `install`, `pin`, `change` y `reconcile`. La selección del destino y el modo de presentación son decisiones distintas.

- **Ventana principal:** acceso directo a Dot desde la barra lateral, fuera de la lista de proyectos.
- **Ambas ventanas:** escritorio y burbuja disponibles a la vez.
- **Solo burbuja:** GPUI minimiza la principal después de abrir la flotante. Restaurar la principal no equivale a reiniciar el agente.
- **Actividad compacta:** muestra estados genéricos y evita exponer títulos o mensajes. El chat completo no está oculto ni anonimizado.
- **Chat flotante:** reutiliza el compositor, los adjuntos compatibles, la cola, las aprobaciones y los controles de conversación.

La ventana flotante se activa de forma opcional. La posición se conserva donde la plataforma permite controlarla. En Wayland nativo la ubicación depende del compositor. La bandeja y el atajo global pueden estar disponibles de manera independiente. En Windows, `Ctrl+Alt+Espacio` alterna Dot y `Ctrl+Shift+U` permite leer o detener la última respuesta terminada en el chat separado.

El paquete [`.themedot`](themedot.md) personaliza el avatar y sus estados visuales. No es un `.gentletheme`, no cambia el proveedor y no ejecuta código. La animación respeta la preferencia de movimiento reducido. El dictado local no implica escucha permanente ni conversación de voz bidireccional continua.

## 4. Cómo se procesa un mensaje

```mermaid
sequenceDiagram
  actor U as Usuario
  participant V as SessionView
  participant P as Pi y extensión Dot
  participant D as Desktop GPUI
  participant E as Engram
  participant M as Modelo
  U->>V: Envía un mensaje
  V->>P: Entrega el turno por el enlace de la sesión
  P->>D: Verifica identidad y modalidad
  opt Turno dedicado y nota compartida autorizada
    D->>E: Comprueba el texto aprobado en gentle-dot
    E-->>D: Resultado o falta de confirmación
  end
  D-->>P: Estado comprobado y memoria permitida, si corresponde
  P->>M: Envía contexto e instrucciones del turno
  opt El modelo propone una acción protegida
    M-->>P: Solicitud de herramienta
    P->>D: Comprueba política, destino y consentimiento
    D-->>P: Autoriza, rechaza o informa que no pudo verificar
  end
  M-->>P: Respuesta
  P-->>V: Eventos de conversación
  V-->>U: Actualiza la vista activa
```

El flujo resume el caso habitual; omite rondas repetidas de herramientas. La extensión [gentle-dot-persona.ts](../crates/pi-rpc/src/remote/gentle-dot-persona.ts) se carga desde Desktop. `lookUp`, `inDot` y `sessionIdentity` comprueban el origen del turno. `dotPersona` registra el comportamiento y `recentExchange` selecciona el intercambio reciente.

**Personalidad:** en un nuevo turno comprobado, el asistente responde de forma concisa en el idioma del usuario. Mover un chat no interrumpe una respuesta ya iniciada. Volver al workspace no convierte automáticamente una solicitud pendiente de Dot en una solicitud ordinaria.

**Contexto:** en el modo dedicado, Pi adapta una copia de los mensajes antes de enviarla al modelo. Conserva el intercambio anterior relevante, el mensaje actual con adjuntos y la cadena activa de herramientas. El historial guardado no se recorta por reducir el contexto enviado al proveedor. Si Desktop deja de poder verificar el turno, la extensión restringe el contexto sin conceder memoria ni herramientas adicionales.

Más detalles: [personalidad y verificación de turnos](gentle-dot-persona.md).

## 5. Memoria, objetivos y datos persistentes

| Dato | Responsable | Regla importante |
|---|---|---|
| Posición, modo y avatar | GPUI | Independientes de la conversación |
| Identidad del asistente | Workspace y marcador local | Se comprueba la huella, no solo el nombre |
| Historial y contexto inmediato | Sesión Pi y extensión | El historial y lo enviado al modelo son distintos |
| Notas, objetivos y recordatorios | Escritorio | Guardar localmente no equivale a compartir |
| Nota compartida | Engram, proyecto `gentle-dot` | Requiere autorización y coincidencia exacta |
| Bots, asignaciones y horarios | Servidor propietario | Una programación puede seguir activa tras revocar el permiso de edición |
| Identidad móvil | Marcador local y servidor | `dot-phone.json` conserva identidad, huella y contadores, no el texto de los objetivos |

La nota compartida usa el ámbito `project`, tema `gentle-dot/shared-note`, con un máximo de 4096 bytes UTF-8. Si Engram no responde, la nota falta o el valor ya no coincide, Dot la omite. No toma silenciosamente la copia local como alternativa. La burbuja discreta no interviene: oculta títulos y mensajes, pero no decide permisos.

Dejar de compartir evita usos futuros por esta función. No borra la copia de Engram ni retira solicitudes enviadas anteriormente. La separación del proyecto `gentle-dot` tampoco redefine los permisos de otras herramientas de memoria configuradas por el usuario.

Referencias: [memoria y objetivos](gentle-dot-memory.md), [memoria de Companion](../crates/app/src/features/companion/memory/dot_memory.rs) y [cliente de notas Engram](../crates/app/src/features/memory/client/dot_note.rs).

## 6. Coordinación de agentes, bots y trabajos

Dot ofrece una vía para pedir acciones a los componentes que ya son propietarios del trabajo. No sustituye al planificador del servidor ni convierte todas las conversaciones en subordinadas del asistente.

| Operación | Destino y condición |
|---|---|
| Consultar conversaciones | Sesiones disponibles para la acción solicitada |
| Enviar un mensaje | Otra sesión local vinculada y lista, identificada por ID |
| Consultar o cancelar trabajo | Job o subagente identificado en su propietario |
| Administrar bots | Bots asignados a Dot o creados con confirmación, en una conexión propietaria compatible |
| Programar trabajo | Primero se consulta el reloj y el horario del host; el cambio requiere su propia autorización |

**Ejemplo:** «Pedile al bot de QA que revise los fallos de lunes a viernes a las 09:00». Dot debe identificar al bot, comprobar que puede administrarlo, consultar el horario del host y presentar la regla y el trabajo a ejecutar. Crear la definición del bot, asignar una tarea, iniciarla y programarla son acciones distintas. Aceptar el envío no demuestra que el trabajo haya terminado.

Retirar un bot de la lista de Dot no lo elimina, no cancela su trabajo ni desactiva automáticamente horarios existentes. Los recordatorios locales de Dot, expresados en UTC, no son las reglas del planificador de bots.

Código: [bots/dot.rs](../crates/app/src/features/bots/dot.rs), `BotAction`, `validate`, `online`, `schedule`, `execute`; [dot_roster.rs](../crates/app/src/features/bots/dot_roster.rs) para la lista administrada.

## 7. Permisos, conectores y MCP

La identidad de Dot la confirma Desktop. Un mensaje, el nombre de una carpeta o una respuesta del modelo no conceden privilegios.

1. **Origen:** comprobar la sesión, el turno y la superficie que solicita la acción.
2. **Política:** aplicar las reglas correspondientes a esa clase de operación.
3. **Consentimiento:** solicitar aprobación cuando corresponda y mostrar el destino y el contenido pertinente.
4. **Destino:** rechazar propuestas vencidas, desconectadas o que ya no correspondan al destinatario.
5. **Ejecución:** mantener los controles propios del agente, el proveedor, el servidor y la cuenta externa.

[dot_permissions.rs](../crates/core/src/dot_permissions.rs) define las políticas de preguntar, permitir o denegar. Un valor ausente o inválido vuelve a preguntar. Las nueve acciones configurables separan listar sesiones, enviar mensajes, listar bots, crear bots, leer asignaciones, enviarlas, iniciarlas, leer horarios y modificarlos.

**Dos interruptores generales del chat propio**, memoria de trabajo y delegación, se aplican siempre y empiezan apagados. El segundo cubre consultar sesiones, enviarles mensajes y usar subagentes. Los bots y los conectores tienen sus propios permisos.

**Los controles MCP son distintos.** GPUI y Dot tienen interruptores independientes, generales y por nombre exacto de herramienta. Habilitar una herramienta no acredita una cuenta ni garantiza que el servidor esté conectado. Una llamada MCP admisible desde Dot requiere aprobación puntual. Deshabilitar una regla invalida las solicitudes correspondientes; volver a habilitarla no revive las anteriores.

Si una herramienta MCP está bloqueada para el solicitante, también se restringen las delegaciones de tareas y mensajes que podrían utilizarla indirectamente. Las consultas sin herramientas se tratan por separado. Si falta la protección local compatible, el asistente dedicado no debe arrancar.

Los conectores se administran desde la configuración principal. La interfaz puede registrar servidores HTTPS compatibles e iniciar la autorización en navegador con confirmación. Dot reutiliza Pi; no instala un proxy MCP propio. El control de acceso no equivale a carga bajo demanda de procesos.

Referencias: [conectores](gentle-dot-connectors.md), [herramientas](gentle-dot-tools.md) y [acciones de la instancia de escritorio](../crates/app/src/platform/instance/dot_action.rs).

## 8. Propiedad de procesos y recuperación

```mermaid
flowchart LR
  A[Vista conectada] -->|Cerrar o devolver el chat| B[Vista desconectada]
  B -->|Conservar trabajo activo| C[Sesión servida en ejecución]
  C -->|Volver a conectar y verificar| A
  C -->|Inactividad y condiciones seguras| D[Sesión hibernada]
  D -->|Reactivar desde el host| A
  C -->|Cierre explícito confirmado| E[Apagado del agente]
```

Este flujo corresponde a sesiones servidas. Un proceso gestionado directamente por el cliente tiene otro ciclo de vida. Cerrar la burbuja, desconectar un cliente, cerrar explícitamente una sesión y finalizar el servidor son acciones diferentes.

- [session/state.rs](../crates/app/src/features/session/state.rs) distingue enlaces directos y servidos.
- [remote/session.rs](../crates/pi-rpc/src/remote/session.rs) implementa `detach` para dejar de seguir una sesión.
- [host.rs](../crates/server/src/host.rs) contiene `spawn_agent`, `spawn_bot`, `hibernate_refusal`, `sweep_idle`, `hibernate` y `wake_locked`. El host protege turnos, preguntas y trabajo de fondo antes de hibernar.
- [pi-rpc/lib.rs](../crates/pi-rpc/src/lib.rs) implementa el apagado del proceso RPC cuando le corresponde al propietario.

Dot no añade un supervisor independiente que reinicie cualquier proceso. La recuperación de la conversación no garantiza recuperar un borrador no guardado después de una caída.

## 9. Acceso móvil y notificaciones

La vista previa reutiliza la aplicación web instalable del servidor de GPUI. No requiere una segunda cuenta de Dot ni otro agente en el teléfono. El flujo previsto mantiene el escritorio y su servidor activos, habilita el acceso al teléfono y utiliza HTTPS y emparejamiento.

[hub/dot.rs](../crates/server/src/hub/dot.rs) usa `Bookmark::matches` para reconocer el chat local. [dot_assistant/phone.rs](../crates/app/src/features/workspace/dot_assistant/phone.rs) y `SessionView::phone_events` conectan el estado del escritorio con las señales para el teléfono.

Las alertas contemplan respuestas, decisiones pendientes, resultados y errores de trabajos y recordatorios. Las de Dot usan texto genérico. La suscripción Web Push es del host y puede incluir otras sesiones con reglas de presentación distintas. La actividad muestreada no es una alarma duradera: pueden perderse avisos durante desconexiones o entre muestras.

**Pendiente de verificación:** entrega real en un dispositivo emparejado, incluida la PWA cerrada. Ver [acceso remoto](remote.md) y [pruebas de push de Dot](../crates/server/web/tests/dot-push.test.mjs).

## 10. Proveedores y evolución pendiente

Dot reutiliza el proveedor y el modelo efectivos de la sesión. La integración con suscripciones nativas de Claude Code y Google Antigravity del PR #1912, relacionado con #1911, es un trabajo separado. La vista previa de Dot y el cambio de proveedores no deben considerarse integrados y verificados conjuntamente.

| Estado | Alcance |
|---|---|
| Presente en el árbol local | Superficies GPUI, sesión dedicada y fijada, extensión de Pi, políticas, memoria, bots, conectores, avatar y rutas móviles |
| Requiere validación adicional | Entrega móvil real, paridad física entre plataformas y compatibilidad completa con otros backends |
| Propuesto, no implementado por Dot | Arranque de MCP al primer uso, suspensión recuperable y límites coordinados de procesos entre sesiones |
| Fuera de las garantías actuales | Escucha permanente, voz dúplex continua, supervisor autónomo universal, registro duradero de todos los resultados y recuperación automática de cualquier tarea |

Para admitir un backend nativo no alcanza con que responda mensajes. Debe verificarse la personalidad por turno, la separación de contexto, el consentimiento, las herramientas, la cancelación, el streaming y la recuperación. Si el backend no ofrece los hooks de Pi, necesita mecanismos equivalentes antes de afirmar paridad.

## 11. Criterios de aceptación para futuras validaciones

Estos son criterios, no resultados de pruebas ejecutadas para este documento.

- [ ] Abrir Dot desde la barra lateral con la burbuja apagada sin cambiar el proyecto de trabajo activo del agente.
- [ ] Fijar una conversación, cambiar de pestaña y devolverla sin duplicar el editor, perder el borrador ni redirigir el destino.
- [ ] Rechazar la sustitución de la conversación o de la máquina después de mostrar una aprobación.
- [ ] Comprobar que un proyecto llamado `gentle-dot` no adquiere por nombre la identidad del asistente.
- [ ] Omitir la nota compartida si cambia en Engram o falla la verificación.
- [ ] Bloquear una herramienta solo en Dot y comprobar que una delegación no permita eludir la regla.
- [ ] Distinguir recepción de un mensaje, inicio de una tarea y confirmación de su resultado.
- [ ] Desconectar la vista durante un trabajo remoto y recuperar la misma sesión sin interrumpirlo.
- [ ] Verificar en un teléfono real la identidad del chat, los avisos genéricos y la ausencia de notificaciones duplicadas.
- [ ] Validar cada proveedor por separado antes de declarar que ofrece las mismas garantías de Dot.

## Lecturas relacionadas

- [Qué debe ser Dot](gentle-dot-plan.md) y [qué hay y qué falta](gentle-dot-estado.md)
- [Guía general de Gentle Dot](gentle-dot.md)
- [Personalidad y contexto](gentle-dot-persona.md)
- [Memoria y objetivos](gentle-dot-memory.md)
- [Conectores](gentle-dot-connectors.md) y [herramientas](gentle-dot-tools.md)
- [Personalización del avatar](themedot.md)
- [Trabajo pendiente](gentle-dot-pending.md)
- [Arquitectura general de GPUI](architecture.md)
