# ADR 0037: Trial of a public tunnel

Status: proposed on 2026-12-28, after the trial of [US-056](../stories/US-056.md)

## Context

The maintainer wants to share a comparison with one trusted person, with a tunnel inside Between and the launch ticket as the only thing that decides who gets in. The trial served only the synthetic demo, from the branch `spike/us-056-tunnel` (`3a2e50c`), which is not merged. It used `libcfd` 0.4.1 over HTTP/2, on macOS arm64. The risks were written down first, in the [threat model](../THREAT_MODEL.md#trial-of-a-public-tunnel).

## What was measured

Five tunnels were open, each for about 10 seconds to 2 minutes. The browser and the requests came from the same Mac, through the public address.

| Question | Result |
| --- | --- |
| Does the viewer work? | Yes, in Chromium, Firefox and WebKit, 3 to 4 seconds after the link is opened. The frame keeps its opaque origin, and the page asked no other host. Firefox reported one blocked request, for the icon of the site |
| Does the ticket hold? | A second browser with the same link was refused in the four sessions where this was tried |
| What does a stranger reach? | The five static files, unchanged. A wrong ticket, no or another origin, a request without a valid session, another path, a query and a body that is too large were all refused |
| Does the edge change or keep answers? | The content was the same. Every answer had `no-store`, and none came from a cache. The edge compresses, adds headers, and redirects `http` to `https` |
| Can a stranger block it? | Not with 80 pages at once, or with 40 requests that never finish. The page still answered. Larger floods were not tried |
| What happens at the end? | Between stops in 0.2 to 0.4 seconds. The address answers with an error of Cloudflare less than a second later, also when the process is killed |
| What if the connection is lost? | The process was paused for about 70 seconds, as a stand-in for sleep. The address gave an error and worked again 1.4 seconds after the process continued. The real network was not switched off |
| How long does the start take? | 6 to 8 seconds until the link is shown |

**A link opened too early can fail for more than a minute.** In the first run, a request sent as soon as the link was shown failed, and the next ones failed for 76 seconds. The later runs first waited until the name of the tunnel existed, which took up to 3 seconds, and then the first request worked. The likely cause is that the computer remembers for a time that a name did not exist. This matters for `--open`.

**Later result (2026-12-28, [US-060](../stories/US-060.md)).** A fixed wait is not enough. At first, the name existed at most 3.1 seconds after the connection in 16 starts. Later, 4 of 9 starts had no name after 5 seconds, and every visitor failed. So Between now asks Cloudflare's own name servers until the name exists. These queries are not encrypted and show the random name of the tunnel to the network of the person who shares.

## The library

- It works without changes to it, and needed about 340 lines of ours. `Server::handle` serves both transports with the same checks. Axum is not needed.
- It does not build with Rust 1.85, because it uses `let` chains, standard since 1.88. The trial turned on that unfinished feature in the compiler. A release must not.
- It adds 34 packages on macOS, to 106. All have permissive licenses. The OSV database listed no advisory for their versions on 2026-12-28. The release binary grows from 2.9 to 6.2 MB.
- The main parts of its source were read, not all, and not its dependencies. It has no `unsafe` code of its own and checks certificates.
- It can start `scutil`, found through `PATH`, if `/etc/resolv.conf` names no server. That was not the case on this Mac. Between starts no other program except to open the browser. It also sends name lookups to the public resolver `1.1.1.1` if the others give no answer.
- It answers WebSocket requests itself, before the checks of Between, with an error. It limits neither the number of streams nor the size of a configuration from the edge.
- It tries to reconnect without end. The session limits of Between still apply.
- It presents itself to Cloudflare as `cloudflared`.

## Recommendation

The approach works, and `libcfd` is a possible way to do it. It should not be merged as it is. Before a real comparison can be shared:

1. Raise the Rust version of the project, as the maintainer wants for security in any case. Done in [US-058](../stories/US-058.md).
2. Document that Cloudflare can technically read and change the comparisons that are shared, which no control of Between prevents. The person who shares decides (maintainer, 2026-12-28, [US-060](../stories/US-060.md)).
3. Show the link only when its name exists.
4. Decide about `scutil` and `1.1.1.1`: accept them, or ask the project for an option.
5. Read the rest of the library, and check advisories again for the version that is used.
6. Try it from another computer and another network, and with the network switched off.
7. Agree on the [rules for real comparisons](../stories/US-056.md#proposed-rules-for-real-comparisons).

## What this does not show

The trial gives no evidence about real code, larger comparisons, long sessions, networks that block the tunnel, a real attack, or the real Safari.
