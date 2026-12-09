# Does it bring in something new to depend on?
if grep -qi "add .* library\|new crate\|new service"; then echo "it adds a dependency, which is the owner's call"; exit 3; fi
exit 0
