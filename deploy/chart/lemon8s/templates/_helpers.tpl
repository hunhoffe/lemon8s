{{- define "lemon8s.selectorLabels" -}}
app.kubernetes.io/name: lemon8s
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/component: lemonade
{{- end }}

{{- define "lemon8s.chartLabels" -}}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ .Chart.Name }}-{{ .Chart.Version | replace "+" "_" }}
{{- end }}

{{- define "lemon8s.labels" -}}
{{ include "lemon8s.selectorLabels" . }}
{{ include "lemon8s.chartLabels" . }}
{{- end }}

{{- define "lemon8s.containerSecurityContext" -}}
allowPrivilegeEscalation: false
readOnlyRootFilesystem: true
capabilities:
  drop:
    - ALL
{{- end }}

{{- define "lemon8s.env" -}}
- name: HOME
  value: /var/lib/lemonade
- name: LEMONADE_DEFAULTS_PATH
  value: /etc/lemonade/defaults.json
- name: LEMONADE_API_KEY
  valueFrom:
    secretKeyRef:
      name: {{ .Values.apiKey.existingSecret | default (printf "%s-api-key" .Release.Name) }}
      key: api-key
{{- end }}

{{- define "lemon8s.volumeMounts" -}}
- name: data
  mountPath: /var/lib/lemonade
- name: defaults
  mountPath: /etc/lemonade
  readOnly: true
- name: run
  mountPath: /run/lemonade
- name: tmp
  mountPath: /tmp
{{- end }}

{{- define "lemon8s.gatewaySelectorLabels" -}}
app.kubernetes.io/name: lemon8s
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/component: gateway
{{- end }}

{{- define "lemon8s.gatewayLabels" -}}
{{ include "lemon8s.gatewaySelectorLabels" . }}
{{ include "lemon8s.chartLabels" . }}
{{- end }}

{{- /* A Model's source and checkpoints, and a ModelDeployment's node and model, can't change, and
a Model's approvals decide its engines' labels, so their names carry a hash of them: changing one in
values makes new objects in place of the old, and no live object changes its label. */}}
{{- define "lemon8s.modelObject" -}}
{{- $root := index . 0 }}
{{- $name := index . 1 }}
{{- $fixed := "" }}
{{- range $root.Values.models }}
{{- if eq .name $name }}
{{- $fixed = toJson (dict "name" $name "source" (.source | default "huggingface") "checkpoints" .checkpoints "approvedFor" (include "lemon8s.approvedFor" (list $root $name) | fromJsonArray)) }}
{{- end }}
{{- end }}
{{- printf "%s-%s" $root.Release.Name (regexReplaceAll "[^a-z0-9.-]+" (lower $name) "-") | trunc 244 | trimSuffix "-" | trimSuffix "." }}-{{ sha256sum $fixed | trunc 8 }}
{{- end }}

{{- /* The tags a model in values is approved for, as JSON: its approvedFor if set, even empty,
otherwise every tag its engines serve. */}}
{{- define "lemon8s.approvedFor" -}}
{{- $root := index . 0 }}
{{- $name := index . 1 }}
{{- $approved := list }}
{{- $explicit := false }}
{{- range $root.Values.models }}
{{- if and (eq .name $name) (hasKey . "approvedFor") }}
{{- $explicit = true }}
{{- $approved = .approvedFor | default list }}
{{- end }}
{{- end }}
{{- if not $explicit }}
{{- range $root.Values.engines }}
{{- if eq .model $name }}
{{- $approved = concat $approved .tags }}
{{- end }}
{{- end }}
{{- end }}
{{- $approved | uniq | sortAlpha | toJson }}
{{- end }}

{{- /* An engine's name also carries its label, its tags and its model's approvals, so a new label
makes a new engine, and data of one label never reaches an engine that held another's. */}}
{{- define "lemon8s.deploymentObject" -}}
{{- $root := index . 0 }}
{{- $engine := index . 1 }}
{{- $model := include "lemon8s.modelObject" (list $root $engine.model) }}
{{- $label := list ($engine.tags | default list | uniq | sortAlpha) (include "lemon8s.approvedFor" (list $root $engine.model) | fromJsonArray) | toJson }}
{{- printf "%s-%s-%s" $root.Release.Name $engine.name (sha256sum (printf "%s/%s/%s" $root.Values.node $model $label) | trunc 8) }}
{{- end }}

{{- define "lemon8s.tlsSource" -}}
{{- $source := .Values.tls.source | default "auto" }}
{{- $certManager := .Capabilities.APIVersions.Has "cert-manager.io/v1" }}
{{- if eq $source "auto" }}
{{- $source = ternary "existing" (ternary "cert-manager" "chart" $certManager) (ne .Values.tls.existingSecret "") }}
{{- end }}
{{- if and (eq $source "existing") (not .Values.tls.existingSecret) }}
{{- fail "tls.source is existing, so set tls.existingSecret" }}
{{- end }}
{{- if and (ne $source "existing") .Values.tls.existingSecret }}
{{- fail (printf "tls.existingSecret is set, but tls.source is %s" $source) }}
{{- end }}
{{- if and (eq $source "cert-manager") (not $certManager) }}
{{- fail "tls.source is cert-manager, but the cluster doesn't serve cert-manager.io/v1" }}
{{- end }}
{{- $source }}
{{- end }}

{{- define "lemon8s.tlsSecret" -}}
{{- ternary .Values.tls.existingSecret (printf "%s-gateway-tls" .Release.Name) (eq (include "lemon8s.tlsSource" .) "existing") }}
{{- end }}

{{- define "lemon8s.clusterName" -}}
{{- printf "lemon8s-%s-%s" .Release.Namespace .Release.Name | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/* A PriorityClass's value is immutable, so its name carries the value. */}}
{{- define "lemon8s.priorityClass" -}}
{{- printf "%s-%d" (include "lemon8s.clusterName" .) (int .Values.priority) }}
{{- end }}
