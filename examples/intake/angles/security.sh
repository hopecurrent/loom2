# Does it touch a secret, or who may do what?
if grep -qi "token\|secret\|password\|key"; then echo "it handles a secret and nothing so far says where secrets may be kept"; exit 3; fi
exit 0
