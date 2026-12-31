# The file that an error is said to be in.

#### an error is in the file that has the command
printf 'f() {\n  nosuch_f\n}\nnosuch_lib\n' > lib; printf '. ./lib\ng() { nosuch_g; }\ng\nf\n(f)\neval nosuch_eval\ntrap nosuch_trap EXIT\n' > main
"$BASH" main 2>&1; "$BASH" -c '. ./lib; f' name 2>&1; echo '. ./lib' | "$BASH" 2>&1 | sed 's/^.*\/lib/lib/'
## STDOUT:
./lib: line 4: nosuch_lib: command not found
main: line 2: nosuch_g: command not found
./lib: line 2: nosuch_f: command not found
./lib: line 2: nosuch_f: command not found
main: line 6: nosuch_eval: command not found
main: line 1: nosuch_trap: command not found
./lib: line 4: nosuch_lib: command not found
./lib: line 2: nosuch_f: command not found
lib: line 4: nosuch_lib: command not found
## END

#### a function from the environment
f() { nosuch_f; }; export -f f; "$BASH" -c f 2>&1 | sed 's/line [0-9]*: //'
## STDOUT:
environment: nosuch_f: command not found
## END
