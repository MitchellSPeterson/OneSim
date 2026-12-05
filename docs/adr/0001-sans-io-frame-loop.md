# The Frame Loop never waits on the Guest

The native host and the browser each kept their own copy of the per-Session frame sequence (tree → Scene → animate → input → Guest messages → Settle rounds), and the two copies drifted apart. We moved that sequence into one Frame Loop crate shared by both Drivers. The Frame Loop is sans-IO: it takes Guest messages, input and ticks, and hands back Scenes, the messages to send, and the reason it is waiting, if it is. Each Driver does the waiting itself: the host blocks on its child process with timeouts, the browser feeds the linked Swift Guest's synchronous reply straight back in, and JS Guests reply when the Worker answers.

## Considered Options

- **A `GuestPort` trait with a blocking `wait_tree`.** Rejected because a browser's main thread can't block, and because the linked Swift Guest replies from inside the call that asked it (re-entrantly), so "send, then wait" doesn't describe it.
- **Keep two Drivers and share helper functions only.** That is what we had. The sequencing between the helpers was the part that drifted, so sharing helpers didn't help.

## Consequences

- Waiting policy (timeouts, the React Native quiet window, the host's `settle` flag) belongs to the Drivers and never moves into the Frame Loop.
- Frame Loop tests are scripted message exchanges. Process-based tests cover only the transport.
