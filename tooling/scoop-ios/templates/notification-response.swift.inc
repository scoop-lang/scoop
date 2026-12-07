        if let response = options.notificationResponse {
            Events.handle(.notificationResponse, in: scene, payload: response)
        }
