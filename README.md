# 🦀 ModularDash - Personal Financial Dashboard

A Rust-based personal financial dashboard for Nepal with plugin architecture, featuring real-time gold/silver prices from FENEGOSIDA and forex rates from Nepal Rastra Bank.

## 🚀 Quick Start

### Option 1: Docker Compose (Recommended)
```bash
# Clone and enter directory
cd modular-dash

# Start the full application
make run

# Or manually:
docker-compose up -d
```

**Access the dashboard at:** http://localhost:8087

### Option 2: Development Mode
```bash
# Start database services only
make dev-local

# Run application locally
cargo run --package modular-dash-core --bin modular-dash
```

## 📊 Features

### ✅ **Implemented:**
- **🏛️ Nepal Rastra Bank Forex Rates**: Real-time USD, EUR, GBP to NPR conversion
- **🥇 FENEGOSIDA Gold & Silver Prices**: Live precious metal prices from official source
- **🎯 Price Target Alerts**: Set alerts for gold, silver, and forex rate thresholds
- **🔄 Real-time Updates**: WebSocket-powered live data updates
- **🐳 Docker Ready**: One-command deployment with Docker Compose
- **📱 Responsive Dashboard**: Clean, mobile-friendly interface

### 🚧 **Coming Soon:**
- **📊 Financial Tracker**: Excel-like interface for personal financial records
- **💱 Currency Benefit Analysis**: USD income tracking with XIRR calculations
- **⏰ Background Scheduler**: Automatic data fetching and updates
- **💾 Advanced Caching**: Redis-based caching for performance

## 🛠️ Development Commands

```bash
make help          # Show all available commands
make run           # Start production environment
make dev           # Start development environment
make dev-local     # Start database only, run app locally
make logs          # View application logs
make stop          # Stop all services
make clean         # Clean up containers and volumes
make test          # Run tests
make health        # Check application health
```

## 🌐 API Endpoints

- **Dashboard**: http://localhost:8087
- **Health Check**: http://localhost:8087/health
- **Forex Rates**: http://localhost:8087/api/forex-rates
- **Price Data**: http://localhost:8087/api/price-data
- **Plugin List**: http://localhost:8087/api/plugins
- **WebSocket**: ws://localhost:8087/ws

## 🏗️ Architecture

```
├── modular-dash-core/          # Main application server (Axum)
├── modular-dash-plugins/       # Plugin system framework
├── plugins/
│   ├── gold-silver-plugin/     # FENEGOSIDA price scraper
│   └── forex-plugin/           # Nepal Rastra Bank API client
├── migrations/                 # Database schema
├── templates/                  # HTML templates
├── static/                     # Static assets
└── docker-compose.yml         # Container orchestration
```

## 🔧 Configuration

Environment variables are set in Docker Compose. For local development, copy `.env` and modify:

```bash
DATABASE_URL=postgresql://postgres:dev_password@localhost:5433/modular_dash_dev
GOLD_SILVER_UPDATE_INTERVAL=60   # seconds
FOREX_UPDATE_INTERVAL=120        # seconds
LOG_LEVEL=info
```

## 📈 Plugin System

ModularDash uses a modular plugin architecture:

- **Event Bus**: Inter-plugin communication
- **Shared Data Store**: Cross-plugin data access
- **WebSocket Integration**: Real-time updates
- **Configuration Management**: Per-plugin settings

## 🗄️ Database

PostgreSQL with automatic migrations:
- Users and preferences
- Historical price data
- Price targets and alerts
- Plugin configurations

## 🐳 Docker Services

- **app**: ModularDash application server
- **postgres**: PostgreSQL 15 database
- **redis**: Redis cache (ready for advanced features)

## 📱 Dashboard Features

The web dashboard provides:
- **Live Data**: Real-time forex rates and precious metal prices
- **Trend Indicators**: Up/down/stable price movements
- **System Status**: Health monitoring for all components
- **Price Targets**: Visual alerts when targets are reached
- **Historical Data**: Price history and trends

## 🔍 Development

### Local Development Setup:
```bash
# Start services
make dev-local

# Install dependencies
cargo build

# Run with hot reloading
cargo run --package modular-dash-core --bin modular-dash

# Run tests
cargo test

# Check application health
make health
```

### Adding New Plugins:
1. Create plugin crate in `plugins/` directory
2. Implement `DashboardPlugin` trait
3. Add to workspace in `Cargo.toml`
4. Register in `main.rs`

## 📊 Monitoring

- **Health Checks**: Built-in health endpoints
- **Logging**: Structured logging with tracing
- **Metrics**: Ready for Prometheus integration
- **WebSocket Status**: Real-time connection monitoring

## 🛡️ Security

- **Input Validation**: All external data is validated
- **Rate Limiting**: Configurable API call limits
- **Plugin Sandboxing**: Isolated plugin execution
- **Secure Configuration**: Environment-based secrets

## 🚀 Production Deployment

```bash
# Production deployment
docker-compose up -d

# Scale if needed
docker-compose up -d --scale app=2

# View logs
docker-compose logs -f

# Health check
curl http://localhost:8087/health
```

## 🤝 Contributing

1. Fork the repository
2. Create a feature branch
3. Make your changes
4. Add tests
5. Submit a pull request

## 📄 License

MIT License - see LICENSE file for details

---

**Built with** 🦀 Rust • ⚡ Axum • 🐳 Docker • 🐘 PostgreSQL