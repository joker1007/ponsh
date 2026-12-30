# An empty name of a directory, which is an error for cd and pushd: it is not where the shell is.

## dialect: bash

#### cd to an empty name fails and changes nothing
cd /usr; cd /tmp
for option in -- -L -P; do cd "$option" ''; echo "$? $PWD $OLDPWD"; done
cd ''; echo "$? $PWD $OLDPWD"
command cd ''; echo $?
builtin cd ''; echo $?
## STDOUT:
1 /tmp /usr
1 /tmp /usr
1 /tmp /usr
1 /tmp /usr
1
1
## END

#### an unset variable as the directory stops a list
cd /tmp
unset target
cd "$target" && echo entered
echo $?
## STDOUT:
1
## END

#### cd to an empty name ends a script under set -e
set -e
cd ''
echo not here
## stdout:
## status: 1

#### an empty name is not looked for in CDPATH
cd /tmp
CDPATH=/usr; cd ''; echo "$? $PWD"
CDPATH=:/usr; cd ''; echo "$? $PWD"
CDPATH=/usr pushd ''; echo "$? $PWD"
## STDOUT:
1 /tmp
1 /tmp
1 /tmp
## END

#### without an operand an empty HOME is where the shell is
cd /usr; cd /tmp
HOME=
cd; echo "$? $PWD $OLDPWD"
cd ~; echo "$? $PWD $OLDPWD"
## STDOUT:
0 /tmp /tmp
1 /tmp /tmp
## END

#### cd - with an empty OLDPWD stays
cd /tmp
OLDPWD=
cd - > /dev/null; echo "$? $PWD $OLDPWD"
## STDOUT:
0 /tmp /tmp
## END

#### pushd with an empty name fails and leaves the stack
cd /tmp
pushd /usr > /dev/null
pushd ''; echo "$? $PWD"
pushd -- ''; echo "$? $PWD"
dirs
## STDOUT:
1 /usr
1 /usr
/usr /tmp
## END

#### pushd -n takes an empty name, and going there fails
cd /tmp
pushd -n '' > /dev/null; echo $?
pushd > /dev/null; echo "$? $PWD"
## STDOUT:
0
1 /tmp
## END

#### popd does not go to an empty name
cd /tmp
pushd -n '' > /dev/null
popd; echo "$? $PWD"
popd +0; echo "$? $PWD"
dirs -p
## STDOUT:
1 /tmp
1 /tmp
/tmp

## END

#### pushd +0 stays also if PWD is empty
cd /tmp
PWD=
pushd +0 > /dev/null; echo $?
## STDOUT:
0
## END
