# ModularDash - Personal Financial Dashboard
# Development and deployment commands

.PHONY: help build run dev stop clean logs test

# Default target
help:
	@echo "ModularDash - Personal Financial Dashboard Commands"
	@echo "=================================================="
	@echo ""
	@echo "🚀 Quick Start:"
	@echo "  make run          - Start the application with Docker Compose"
	@echo "  make dev          - Start development environment"
	@echo "  make stop         - Stop all services"
	@echo ""
	@echo "🛠️  Development:"
	@echo "  make dev-local    - Start only database, run app locally"
	@echo "  make test         - Run tests"
	@echo "  make build        - Build the application"
	@echo "  make clean        - Clean up containers and volumes"
	@echo ""
	@echo "📊 Monitoring:"
	@echo "  make logs         - Show application logs"
	@echo "  make logs-db      - Show database logs"
	@echo "  make status       - Show service status"
	@echo ""
	@echo "🗄️  Database:"
	@echo "  make db-shell     - Connect to database shell"
	@echo "  make db-reset     - Reset database (WARNING: deletes all data)"
	@echo ""

# Production deployment
run:
	@echo "🚀 Starting ModularDash..."
	docker-compose up -d
	@echo "✅ ModularDash is running at http://localhost:8087"
	@echo "📊 Dashboard: http://localhost:8087"
	@echo "❤️  Health Check: http://localhost:8087/health"

# Development environment
dev:
	@echo "🛠️  Starting development environment..."
	docker-compose -f docker-compose.dev.yml up -d
	@echo "✅ Development database ready at localhost:5433"
	@echo "🔧 Run locally: cargo run --package modular-dash-core --bin modular-dash"

# Development with local app
dev-local:
	@echo "🛠️  Starting development database only..."
	docker-compose -f docker-compose.dev.yml up -d postgres redis
	@echo "✅ Services ready. Set DATABASE_URL=postgresql://postgres:dev_password@localhost:5433/modular_dash_dev"
	@echo "🔧 Run: cargo run --package modular-dash-core --bin modular-dash"

# Stop all services
stop:
	@echo "🛑 Stopping ModularDash services..."
	docker-compose down
	docker-compose -f docker-compose.dev.yml down

# Build application
build:
	@echo "🔨 Building ModularDash..."
	docker-compose build

# Clean up everything
clean:
	@echo "🧹 Cleaning up containers, networks, and volumes..."
	docker-compose down --volumes --remove-orphans
	docker-compose -f docker-compose.dev.yml down --volumes --remove-orphans
	docker system prune -f

# Show logs
logs:
	docker-compose logs -f app

logs-db:
	docker-compose logs -f postgres

# Service status
status:
	@echo "📊 Service Status:"
	@docker-compose ps

# Database shell
db-shell:
	docker-compose exec postgres psql -U postgres -d modular_dash

db-shell-dev:
	docker-compose -f docker-compose.dev.yml exec postgres psql -U postgres -d modular_dash_dev

# Reset database (WARNING)
db-reset:
	@echo "⚠️  This will delete all data! Press Ctrl+C to cancel, or Enter to continue..."
	@read
	docker-compose down postgres
	docker volume rm modular-dash_postgres_data || true
	docker-compose up -d postgres
	@echo "🗄️  Database reset complete"

# Run tests
test:
	@echo "🧪 Running tests..."
	cargo test

# Quick health check
health:
	@echo "❤️  Checking ModularDash health..."
	@curl -s http://localhost:8087/health | jq . || echo "❌ Service not responding"

# View application URLs
urls:
	@echo "🔗 ModularDash URLs:"
	@echo "📊 Dashboard: http://localhost:8087"
	@echo "❤️  Health: http://localhost:8087/health"
	@echo "🔧 API: http://localhost:8087/api/plugins"
	@echo "💱 Forex: http://localhost:8087/api/forex-rates"
	@echo "💰 Prices: http://localhost:8087/api/price-data"