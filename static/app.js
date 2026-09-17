// ModularDash Client-side JavaScript

document.addEventListener('DOMContentLoaded', function() {
    console.log('ModularDash dashboard initialized');

    // Initialize dashboard functionality
    initializeWebSocket();
    initializeErrorHandling();
    initializePerformanceMonitoring();
});

// WebSocket connection management
function initializeWebSocket() {
    let wsConnection = null;
    let reconnectAttempts = 0;
    let reconnectTimer = null;
    let intentionallyClosed = false;

    function connectWebSocket() {
        try {
            const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
            const wsUrl = `${protocol}//${window.location.host}/ws`;

            wsConnection = new WebSocket(wsUrl);

            wsConnection.onopen = function(event) {
                console.log('WebSocket connected');
                reconnectAttempts = 0;
                updateConnectionStatus('connected');
            };

            wsConnection.onmessage = function(event) {
                try {
                    const data = JSON.parse(event.data);
                    handleWebSocketMessage(data);
                } catch (e) {
                    console.error('Error parsing WebSocket message:', e);
                }
            };

            wsConnection.onclose = function(event) {
                console.log('WebSocket connection closed');
                updateConnectionStatus('disconnected');

                if (!intentionallyClosed) scheduleReconnect();
            };

            wsConnection.onerror = function(error) {
                console.error('WebSocket error:', error);
                updateConnectionStatus('error');
            };

        } catch (e) {
            console.error('Failed to create WebSocket connection:', e);
            updateConnectionStatus('error');
        }
    }

    function handleWebSocketMessage(data) {
        switch (data.type) {
            case 'connection':
                console.log('WebSocket connection confirmed:', data.connection_id);
                break;

            case 'event':
                handlePluginEvent(data.data);
                break;

            case 'heartbeat':
                // Update last seen timestamp
                console.debug('Heartbeat received');
                break;

            case 'data':
                updateWidgetData(data.plugin, data.data);
                break;

            case 'widget_refresh':
                refreshWidget(data.plugin);
                break;

            case 'error':
                console.error('WebSocket error message:', data.message);
                showNotification(data.message, 'error');
                break;

            default:
                console.log('Unknown WebSocket message type:', data.type);
        }
    }

    function scheduleReconnect() {
        if (reconnectTimer || document.visibilityState === 'hidden') return;
        const delay = Math.min(30000, 1000 * Math.pow(2, reconnectAttempts++));
        reconnectTimer = setTimeout(() => {
            reconnectTimer = null;
            connectWebSocket();
        }, delay);
    }

    document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible' && (!wsConnection || wsConnection.readyState !== WebSocket.OPEN)) {
            scheduleReconnect();
        }
    });

    // Start WebSocket connection
    connectWebSocket();

    // Send periodic health check
    setInterval(() => {
        if (wsConnection && wsConnection.readyState === WebSocket.OPEN) {
            wsConnection.send(JSON.stringify({
                type: 'get_data',
                plugin: 'health',
                timestamp: new Date().toISOString()
            }));
        }
    }, 60000); // Every minute
}

// Update connection status indicator
function updateConnectionStatus(status) {
    const statusElement = document.getElementById('connection-status');
    if (!statusElement) return;

    statusElement.className = `connection-status ${status}`;

    const statusText = {
        'connected': 'Connected',
        'disconnected': 'Disconnected',
        'error': 'Connection Error',
        'failed': 'Connection Failed'
    };

    statusElement.textContent = statusText[status] || status;
}

// Handle plugin events from WebSocket
function handlePluginEvent(event) {
    console.log('Plugin event received:', event);

    switch (event.type || event) {
        case 'PriceUpdated':
            updatePriceDisplay(event.asset, event.price, event.currency);
            break;

        case 'ForexRateUpdated':
            updateForexDisplay(event.from_currency, event.to_currency, event.buy_rate, event.sell_rate);
            break;

        case 'TargetReached':
            showNotification(`Price target reached for ${event.asset}: ${event.current_price}`, 'success');
            break;

        case 'DataFetchError':
            showNotification(`Data fetch error for ${event.plugin}: ${event.error}`, 'error');
            break;

        default:
            console.log('Unhandled plugin event:', event);
    }
}

// Update price display in widgets
function updatePriceDisplay(asset, price, currency) {
    const priceElements = document.querySelectorAll(`[data-asset="${asset}"] .price-value`);
    priceElements.forEach(element => {
        element.textContent = `${price} ${currency}`;
        element.classList.add('updated');
        setTimeout(() => element.classList.remove('updated'), 1000);
    });
}

// Update forex rate display
function updateForexDisplay(fromCurrency, toCurrency, buyRate, sellRate) {
    const forexKey = `${fromCurrency}_${toCurrency}`;
    const buyElement = document.querySelector(`[data-forex="${forexKey}"] .buy-rate`);
    const sellElement = document.querySelector(`[data-forex="${forexKey}"] .sell-rate`);

    if (buyElement) {
        buyElement.textContent = buyRate.toFixed(4);
        buyElement.classList.add('updated');
        setTimeout(() => buyElement.classList.remove('updated'), 1000);
    }

    if (sellElement) {
        sellElement.textContent = sellRate.toFixed(4);
        sellElement.classList.add('updated');
        setTimeout(() => sellElement.classList.remove('updated'), 1000);
    }
}

// Update widget data
function updateWidgetData(plugin, data) {
    const widgetElement = document.getElementById(`${plugin}-widget`);
    if (!widgetElement) return;

    // Add timestamp to show last update
    const timestampElement = widgetElement.querySelector('.last-updated') ||
                            document.createElement('div');
    timestampElement.className = 'last-updated text-muted text-sm';
    timestampElement.textContent = `Last updated: ${new Date().toLocaleTimeString()}`;

    if (!widgetElement.querySelector('.last-updated')) {
        widgetElement.appendChild(timestampElement);
    }

    // Flash update indicator
    widgetElement.classList.add('widget-updated');
    setTimeout(() => widgetElement.classList.remove('widget-updated'), 500);
}

// Refresh specific widget
function refreshWidget(plugin) {
    console.log(`Refreshing widget: ${plugin}`);
    const widgetContent = document.querySelector(`#${plugin}-widget .widget-content`);
    if (widgetContent) {
        htmx.trigger(widgetContent, 'refresh');
    }
}

// Error handling and logging
function initializeErrorHandling() {
    window.addEventListener('error', function(e) {
        console.error('JavaScript error:', e.error);
        showNotification('A client-side error occurred. Please refresh the page.', 'error');
    });

    window.addEventListener('unhandledrejection', function(e) {
        console.error('Unhandled promise rejection:', e.reason);
        showNotification('An unexpected error occurred.', 'error');
    });

    document.body.addEventListener('htmx:responseError', function(e) {
        const detail = e.detail || {};
        const element = detail.elt;
        if (element) {
            element.classList.add('request-failed');
            setTimeout(() => element.classList.remove('request-failed'), 1800);
        }
    });
}

// Performance monitoring
function initializePerformanceMonitoring() {
    // Monitor page load performance
    window.addEventListener('load', function() {
        if (window.performance && window.performance.timing) {
            const loadTime = window.performance.timing.loadEventEnd -
                           window.performance.timing.navigationStart;
            console.log(`Page load time: ${loadTime}ms`);

            if (loadTime > 5000) { // More than 5 seconds
                console.warn('Slow page load detected');
            }
        }
    });

    // Monitor widget update performance
    document.body.addEventListener('htmx:afterRequest', function(e) {
        const duration = e.detail.requestConfig.timeout || 0;
        if (duration > 2000) { // More than 2 seconds
            console.warn(`Slow widget update: ${e.detail.requestConfig.path} took ${duration}ms`);
        }
    });
}

// Show notification messages
function showNotification(message, type = 'info') {
    const notification = document.createElement('div');
    notification.className = `notification notification-${type}`;
    notification.innerHTML = `
        <span>${message}</span>
        <button onclick="this.parentElement.remove()" style="float: right; background: none; border: none; font-size: 1.2em;">&times;</button>
    `;

    // Add notification styles if not already present
    if (!document.querySelector('#notification-styles')) {
        const styles = document.createElement('style');
        styles.id = 'notification-styles';
        styles.textContent = `
            .notification {
                position: fixed;
                top: 50px;
                right: 20px;
                padding: 15px 20px;
                border-radius: 4px;
                box-shadow: 0 4px 8px rgba(0,0,0,0.1);
                z-index: 10000;
                max-width: 400px;
                animation: slideIn 0.3s ease;
            }
            .notification-info { background: #d1ecf1; color: #0c5460; border-left: 4px solid #17a2b8; }
            .notification-success { background: #d4edda; color: #155724; border-left: 4px solid #28a745; }
            .notification-error { background: #f8d7da; color: #721c24; border-left: 4px solid #dc3545; }
            .notification-warning { background: #fff3cd; color: #856404; border-left: 4px solid #ffc107; }
            @keyframes slideIn { from { transform: translateX(100%); } to { transform: translateX(0); } }
        `;
        document.head.appendChild(styles);
    }

    document.body.appendChild(notification);

    // Auto-remove after 5 seconds
    setTimeout(() => {
        if (notification.parentElement) {
            notification.remove();
        }
    }, 5000);
}

// Utility functions for widgets
window.ModularDash = {
    showNotification,
    updatePriceDisplay,
    updateForexDisplay,
    formatCurrency: function(amount, currency = 'NPR') {
        return new Intl.NumberFormat('en-NP', {
            style: 'currency',
            currency: currency === 'NPR' ? 'USD' : currency, // NPR not supported, use USD format
            minimumFractionDigits: 2
        }).format(amount);
    },
    formatPercentage: function(value) {
        return `${value >= 0 ? '+' : ''}${value.toFixed(2)}%`;
    },
    formatNumber: function(value) {
        return new Intl.NumberFormat('en-NP').format(value);
    }
};
