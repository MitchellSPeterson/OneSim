# OneSim

OneSim runs unmodified SwiftUI, React Native and Compose app code and draws it the way iOS or Android would, so people and agents can see and drive an app without a phone or a simulator.

## Language

**Guest**:
The app code for one **Session**, running against OneSim's stand-in for its UI framework and talking to the host only in protocol messages.
_Avoid_: client, app process (a guest may run in-process)

**Session**:
One running app: a **Guest** plus everything needed to show and drive it.
_Avoid_: instance, run

**Scene**:
The laid-out, framework-neutral picture of a **Session** at one moment: what to draw, what can be hit, and what can scroll.
_Avoid_: frame (a frame is the pixels drawn from a scene), render tree

**Frame Loop**:
The part of a **Session** that turns **Guest** trees and user input into **Scenes** and into messages for the **Guest**, without ever waiting on the **Guest** itself.
_Avoid_: pipeline, session core, engine

**Driver**:
Whatever owns a **Session**'s **Frame Loop** and carries its messages to and from the **Guest**: the native host (a child process) or the browser (in-process or a worker).
_Avoid_: transport, runner, backend (backend means the CPU or GPU renderer)

**Session clock**:
The **Session**'s own time, moved only by the **Frame Loop**'s ticks (`--wait N` moves it exactly N ms). Animations in SwiftUI and React Native **Guests** run on it; JS timers and `Date.now` stay on the wall clock.
_Avoid_: animation clock, game time

**Settle round**:
One exchange in which the **Frame Loop** tells the **Guest** something it measured (shape sizes, geometry, scroll position, text layout) and needs the **Guest**'s next tree before the **Scene** is correct.
_Avoid_: layout pass, sync
