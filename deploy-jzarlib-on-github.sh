#!/bin/sh
set -eu

cargo build --release -p czarlib
mvn -f bindings/jzarlib-ffm/pom.xml deploy
sh bindings/jzarlib-jni/build-native.sh
mvn -f bindings/jzarlib-jni/pom.xml deploy
