// The shape of a threading: the file that deploys one weave
// (decision 0022), as the loom reads it today. A mirror of the reader,
// crates/engine/src/host.rs (`HostDocument`), not a second authority.
//
//   cue vet -d '#Threading' cue/ examples/dev.json
//
// The reader reads `null` under an optional key as no key at all; this
// schema refuses it. Write the key, or leave it out.
package stoe

import (
	"list"
	"strings"
)

#Threading: close({
	// The weave, as a path.
	weave?:  string
	port?:   int & >=0 & <=65535
	listen?: string
	// Where the records are kept across a restart.
	data?: string
	// The leaf for each name a state's command line may be.
	leaves?: [string]: #Leaf
	// The bearer token, read from the environment.
	token?: #FromEnv
	// Where the events go (decision 0023).
	adapters?: [...#Adapter]
	// The image every command runs in, as `docker run` takes it (decision
	// 0029): on a laptop, a new container of it for each command. The
	// Worker reads it and uses the image its wrangler.jsonc names.
	image?: string
	// The variables a command's container is handed, by name (decision
	// 0031, point 4): with `image`, each one set on the laptop is passed as
	// `docker run -e NAME`, its value never written. The Worker reads it
	// and does nothing with it.
	variables?: [...=~"^[A-Za-z_][A-Za-z0-9_]*$"]
})

// #Leaf is a command and how long it may run. With no command, the
// command is the file leaves/<name>, or the line itself.
#Leaf: close({
	command?: string
	limit?:   #Duration
})

// #FromEnv is a secret, or an address held as a secret is (decision 0031,
// point 2), read from the environment variable it names.
#FromEnv: close({env: string})

// #Adapter is a command handed each event, or an address each event is
// posted to; `events` names the kinds it takes, all of them when left out.
#Adapter: close({
	command: string
	events?: [...#EventType]
}) | close({
	url: string | #FromEnv
	headers?: [string]: string | #FromEnv
	events?: [...#EventType]
})

// The six kinds of event (crates/engine/src/event.rs, `Kind::type_name`).
#EventType: "stoelzl.record.posted" | "stoelzl.record.refused" |
	"stoelzl.record.moved" | "stoelzl.record.gone" |
	"stoelzl.command.started" | "stoelzl.command.ended"

// #WeaveAndThreading is a weave and the threading that deploys it, read
// together: cue/check puts them under `weave` and `threading`. Beside what
// each says of itself, it says no to a leaf that no state's command names,
// which the loom accepts and never runs: most likely a typo. Not a rule of
// the loom; ask for it.
#WeaveAndThreading: {
	weave:     #Weave
	threading: #Threading

	// The names a state's command may look a leaf up by: a line that is a
	// string, or the program, the first of a list.
	_lines: [for _, body in weave.state for k in _verbs if body[k] != _|_ {
		*body[k][0] | body[k]
	}]
	_unused: [for name, _ in *threading.leaves | {} if !list.Contains(_lines, name) {
		"leaf \"\(name)\" is named by no state's command: the states run \(strings.Join(_lines, ", "))"
	}]
	if len(_unused) > 0 {
		error(strings.Join(_unused, "\n"))
	}
}
