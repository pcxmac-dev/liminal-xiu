# Xiu commands

`xiu-command` defines the interface shared by Xiu, compiled-in plug-ins and the future CLI (terminal design §11, D23 Q20). A plug-in implements the `Command` trait so it can own state, such as a handle to a log reader. A command declares its name path, help line, usage, access rating and execution thread. The host authenticates the caller, checks the rating, and passes the arguments following the longest matching path to `run`. Help lists paths in word-by-word lexical order. A duplicate registration leaves the first command in place.

`Context` covers presentation settings and window metadata. It exposes scheme information, animation and overlay state, version, backend text, command descriptions, a title setter and a scene reset. A command sends bytes through separate stdout and stderr methods. A closed output sink lets a streaming command stop. Window commands run on the UI thread. A long command such as `log tail --follow` declares a worker and can carry its plug-in's reader.

| Rating | Caller requirements |
| --- | --- |
| Query | Matching OS account and integrity at least the window's |
| Act | Query requirements and the window's OS session |
| Log | Act requirements and the signed-in Xiu session is the admin |

The window obtains these facts from the connection and its own session. Command arguments supply none of them. The line shell and authenticated command server share the built-ins. The `scene` command requires Act access. Only `scene reset` queues a fresh scene for the owning window. Invalid arguments produce a fixed usage error.

CLI audit records identify commands by registration order, starting at 1. Unknown commands use 0. Append new built-ins after existing registrations to preserve older IDs. The original eight end with `version`, and `scene` has ID 9. Help remains alphabetical.

## Version 1 wire format

Each direction starts with the version byte `01`. Each field has a one-byte tag, a little-endian u32 payload length and that many payload bytes. One call is allowed per connection. The maximum encoded call length is 65,536 bytes, including the version and all headers. The window has five seconds from connection to a complete call.

| Top-level tag | Payload |
| --- | --- |
| 1 · Call | Nested argument, tab, folder and size fields |
| 2 · Out | Up to 65,536 bytes of standard output |
| 3 · Err | Up to 65,536 bytes of standard error |
| 4 · End | One byte giving the final status |

Inside Call, tag 1 supplies one UTF-8 argument and can repeat in order, including empty strings. Tag 2 is the optional eight-byte little-endian tab ID. Tag 3 is required and carries the caller's folder as raw bytes. Tag 4 is optional and carries little-endian u16 columns followed by u16 rows. The decoder skips unknown nested fields using their lengths. Each answer ends with exactly one End. Status codes are 0 for done, 1 for failed, 2 for usage and 4 for refused. The CLI produces 3 locally when no window answers.
