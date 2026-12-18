# finch-console

Create one `Console::new(identity.node)` per boot. The clock and media peer
start unset. Keep both choices in RAM.

1. Give BLE pairing priority. Call `console.cancel()` when pairing starts,
   draw only the passkey prompt, and ignore keyboard input until pairing ends.
2. Otherwise, call `console.draw(app.ui(), frame)?`. Flush the frame and
   apply brightness before reading keys. Cancel on display failure. The console
   draws the normal UI, adds shortcuts to Setup, and replaces Setup while
   editing. A clock choice needs a successful warning draw before **Y** works.
3. Match `console.key(app.ui().screen(), key)` for each input. Forward only
   `Action::Pass` to `app.key(ms, key)`. Consume `Action::Handled` locally.
4. On `Action::Radio(clock)`, stop the previous session and reset the cap.
   **0** revokes permission. Require both `Some(clock)` from `console.clock()`
   and an applied region from `app.region()` before initialization. Follow
   [the runtime connection steps](../runtime/README.md#connect-the-board).
5. On `Action::Peer(peer)`, discard transfers for the old peer. Use
   `console.peer()` for the next FF1 connection and voice transfers.
   **Delete** clears the peer. Keep media off when the peer is unset.

The peer editor rejects this node, broadcast, and the
[reserved IDs 0 through 9](https://github.com/meshtastic/firmware/blob/4a8598314d4abc541f21f5481d331ce0dbeedd4f/src/mesh/NodeDB.cpp).
LongFast is public. A node ID does not authenticate a sender.
