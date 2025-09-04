#!/bin/bash

mkdir -p tests/output

for csv in tests/samples/*.csv; do
    if [[ $(basename "$csv") != "accounts.csv" ]]; then
        echo "Testing $csv..."
        output_filename="output_$(basename "$csv")"

        cargo run -- "$csv" > "tests/output/$output_filename"

        echo "Output saved to tests/output/$output_filename"
        echo "---"
    fi
done
