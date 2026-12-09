# Does it change something others already rely on?
if grep -qi "rename\|remove\|replace"; then grep -qi "breaks\|nothing relies" || echo "it changes something existing and does not say what breaks"; fi
exit 0
