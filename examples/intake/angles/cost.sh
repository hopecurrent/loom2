# Does it spend money or run all the time?
if grep -qi "always on\|every second\|paid plan"; then echo "it costs money to run, which is the owner's call"; exit 3; fi
exit 0
