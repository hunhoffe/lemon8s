terraform {
  required_providers {
    coder = {
      source  = "coder/coder"
      version = "2.20.0"
    }
    kubernetes = {
      source  = "hashicorp/kubernetes"
      version = "3.6.0"
    }
  }
}

variable "image" {
  type        = string
  description = "The workspace image, built from deploy/coder/claude-code."
  default     = "lemon8s-claude-code:dev"
}

variable "model" {
  type        = string
  description = "The model Claude Code asks the gateway for, by its name in the chart's models."
}

variable "context_tokens" {
  type        = number
  description = "The ctxSize of the engine that serves the model, so Claude Code knows how much its context holds."
}

variable "max_output_tokens" {
  type        = number
  description = "The most tokens Claude Code asks for in one answer, which it keeps room for inside context_tokens."
  default     = 4096
}

variable "gateway" {
  type        = string
  description = "The lemon8s gateway's address, https://RELEASE.NAMESPACE.svc:PORT for its chart's release."
  default     = "https://lemonade.lemonade.svc:13308"
}

data "coder_workspace" "me" {}
data "coder_workspace_owner" "me" {}

locals {
  name = "coder-${data.coder_workspace.me.id}"
  labels = {
    "app.kubernetes.io/name"     = "coder-workspace"
    "app.kubernetes.io/instance" = local.name
  }
  claude_code = {
    ANTHROPIC_BASE_URL                       = var.gateway
    NODE_EXTRA_CA_CERTS                      = "/etc/lemon8s/ca.crt"
    ANTHROPIC_MODEL                          = var.model
    ANTHROPIC_DEFAULT_OPUS_MODEL             = var.model
    ANTHROPIC_DEFAULT_SONNET_MODEL           = var.model
    ANTHROPIC_DEFAULT_HAIKU_MODEL            = var.model
    CLAUDE_CODE_SUBAGENT_MODEL               = var.model
    CLAUDE_CODE_MAX_CONTEXT_TOKENS           = tostring(var.context_tokens)
    CLAUDE_CODE_MAX_OUTPUT_TOKENS            = tostring(var.max_output_tokens)
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC = "1"
    CLAUDE_CODE_ATTRIBUTION_HEADER           = "0"
    DISABLE_AUTOUPDATER                      = "1"
  }
}

resource "coder_agent" "main" {
  os   = "linux"
  arch = "amd64"
  dir  = "/home/coder"
  # The agent's token is in the environment the AI agent runs in, so it mustn't reach the person's Git keys or tokens.
  api_key_scope = "no_user_data"
}

resource "coder_app" "claude" {
  agent_id     = coder_agent.main.id
  slug         = "claude"
  display_name = "Claude Code"
  icon         = "/icon/claude.svg"
  command      = "claude"
}

resource "kubernetes_persistent_volume_claim_v1" "home" {
  metadata {
    name      = "${local.name}-home"
    namespace = "agents"
    labels    = local.labels
  }
  wait_until_bound = false
  spec {
    access_modes = ["ReadWriteOnce"]
    resources {
      requests = {
        storage = "10Gi"
      }
    }
  }
  lifecycle {
    ignore_changes = all
  }
}

resource "kubernetes_deployment_v1" "main" {
  count            = data.coder_workspace.me.start_count
  wait_for_rollout = false
  metadata {
    name      = local.name
    namespace = "agents"
    labels    = local.labels
  }
  spec {
    replicas = 1
    selector {
      match_labels = local.labels
    }
    strategy {
      type = "Recreate"
    }
    template {
      metadata {
        labels = local.labels
      }
      spec {
        automount_service_account_token = false
        security_context {
          run_as_user     = 1000
          run_as_group    = 1000
          run_as_non_root = true
          fs_group        = 1000
          seccomp_profile {
            type = "RuntimeDefault"
          }
        }
        container {
          name    = "dev"
          image   = var.image
          command = ["sh", "-c", coder_agent.main.init_script]
          security_context {
            # Unset, the provider writes false here, which restricted Pod Security refuses.
            run_as_non_root            = true
            allow_privilege_escalation = false
            capabilities {
              drop = ["ALL"]
            }
          }
          env {
            name  = "CODER_AGENT_TOKEN"
            value = coder_agent.main.token
          }
          env {
            name = "ANTHROPIC_AUTH_TOKEN"
            value_from {
              secret_key_ref {
                name = "lemon8s-key-${data.coder_workspace_owner.me.id}"
                key  = "key"
              }
            }
          }
          dynamic "env" {
            for_each = local.claude_code
            content {
              name  = env.key
              value = env.value
            }
          }
          resources {
            requests = {
              cpu    = "250m"
              memory = "512Mi"
            }
            limits = {
              cpu    = "2"
              memory = "2Gi"
            }
          }
          volume_mount {
            name       = "home"
            mount_path = "/home/coder"
          }
          volume_mount {
            name       = "lemon8s-ca"
            mount_path = "/etc/lemon8s"
            read_only  = true
          }
        }
        volume {
          name = "home"
          persistent_volume_claim {
            claim_name = kubernetes_persistent_volume_claim_v1.home.metadata[0].name
          }
        }
        volume {
          name = "lemon8s-ca"
          config_map {
            name = "lemon8s-ca"
          }
        }
      }
    }
  }
}
