#!/bin/zsh
# Builds build/Timbre.app. Set CODESIGN_IDENTITY to sign with a certificate rather than ad hoc.
set -euo pipefail
cd "${0:A:h}/.."

app=build/Timbre.app

scripts/swiftpm.sh build -c release --product Timbre
binaries=$(scripts/swiftpm.sh build -c release --show-bin-path)

rm -rf $app
mkdir -p $app/Contents/{MacOS,Resources}
cp $binaries/Timbre $app/Contents/MacOS/
cp Resources/Info.plist $app/Contents/
cp LICENCE $app/Contents/Resources/
swift scripts/make-icon.swift $app/Contents/Resources/Timbre.icns

codesign --force --options runtime --sign ${CODESIGN_IDENTITY:--} $app
echo "Built $app"
