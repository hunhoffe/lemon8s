#!/usr/bin/env bash
# Install Prometheus and Perses with the dashboards playbook's commands, as written, and check
# that each of the dashboard's queries, as Perses loaded it, returns data through Perses.
set -euo pipefail

tr -d '\r' < docs/playbooks/dashboards.md | sed -n '/^## Install Prometheus and Perses$/,/^## Open it$/p' |
  grep '^helm ' > "$RUNNER_TEMP/dashboards.sh"
[ "$(grep -c . "$RUNNER_TEMP/dashboards.sh")" = 3 ]
bash -e "$RUNNER_TEMP/dashboards.sh"
kubectl -n monitoring wait --for=create statefulset/prometheus-kube-prometheus-stack-prometheus --timeout=3m
kubectl -n monitoring rollout status statefulset/prometheus-kube-prometheus-stack-prometheus --timeout=5m
kubectl -n monitoring rollout status statefulset/perses --timeout=5m
kubectl -n monitoring rollout status daemonset/kube-prometheus-stack-prometheus-node-exporter --timeout=5m
kubectl -n monitoring port-forward svc/perses 18080:8080 >"$RUNNER_TEMP/port-forward-perses.log" 2>&1 &
perses=http://localhost:18080

for _ in $(seq 60); do
  curl -fs -o "$RUNNER_TEMP/dashboard.json" "$perses/api/v1/projects/lemonnetes/dashboards/lemonnetes" && break
  sleep 5
done
jq -r '.spec.panels | to_entries[] | .key as $panel | .value.spec.queries[] | "\($panel)\t\(.spec.plugin.spec.query)"' \
  "$RUNNER_TEMP/dashboard.json" | tr -d '\r' > "$RUNNER_TEMP/queries.tsv"
[ "$(grep -c . "$RUNNER_TEMP/queries.tsv")" = "$(grep -c '^ *query:' deploy/chart/lemonnetes/files/dashboard.yaml)" ]

while IFS=$'\t' read -r panel query; do
  answered=false
  for _ in $(seq 60); do
    answer=$(curl -fsS --data-urlencode "query=${query//\$__rate_interval/1m}" "$perses/proxy/globaldatasources/prometheus/api/v1/query") || answer='{}'
    found=$(jq '.data.result | length' <<< "$answer" | tr -d '\r')
    if [ "$found" -gt 0 ]; then
      answered=true
      break
    fi
    # Without an AMD GPU, as on a runner, node-exporter's drm collector finds nothing to report.
    if [[ $query == node_drm_* ]] && jq -e '.status == "success"' <<< "$answer" >/dev/null; then
      answered=true
      break
    fi
    sleep 5
  done
  if [ "$answered" != true ]; then
    echo "no data: $query"
    exit 1
  fi
  echo "$panel: $found series for $query"
done < "$RUNNER_TEMP/queries.tsv"
