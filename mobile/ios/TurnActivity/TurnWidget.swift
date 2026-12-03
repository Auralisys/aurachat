import ActivityKit
import SwiftUI
import WidgetKit
import UIKit

@main
struct TurnWidget: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: TurnAttributes.self) { context in
      HStack(spacing: 12) {
        identity(context.attributes, size: 40).accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 4) {
          if !context.state.terminal {
            HStack {
              AuralisysMark().fill(.white).frame(width: 14, height: 14).accessibilityHidden(true)
              Text(context.isStale ? "In attesa di aggiornamenti" : context.state.label)
              if !context.isStale && context.state.phase == "running" {
                Text(context.attributes.started, style: .timer).monospacedDigit()
              }
            }.font(.caption).foregroundStyle(.secondary)
          }
          Text(context.attributes.title).font(.headline).lineLimit(1).privacySensitive()
          if context.state.terminal {
            Text(context.state.label).font(.subheadline).foregroundStyle(.secondary)
          } else if !context.isStale && !context.state.preview.isEmpty {
            Text(context.state.preview).font(.subheadline).lineLimit(2).privacySensitive()
          }
        }
        Spacer(minLength: 0)
      }.padding().activityBackgroundTint(.black.opacity(0.82))
        .foregroundStyle(.white).activitySystemActionForegroundColor(.white)
        .widgetURL(context.attributes.chatURL)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          HStack(spacing: 8) {
            AuralisysMark().fill(.white).frame(width: 20, height: 20)
            if context.attributes.avatar != nil { identity(context.attributes, size: 28) }
          }.accessibilityHidden(true)
        }
        DynamicIslandExpandedRegion(.trailing) {
          if !context.state.terminal && !context.isStale && context.state.phase == "running" {
            Text(context.attributes.started, style: .timer).monospacedDigit()
          }
        }
        DynamicIslandExpandedRegion(.bottom) {
          VStack(alignment: .leading, spacing: 4) {
            Text(context.attributes.title).font(.headline).lineLimit(1)
            Text(context.state.terminal ? context.state.label : context.isStale || context.state.phase == "stale" ? "In attesa di aggiornamenti" : context.state.preview)
              .font(.caption).lineLimit(2)
          }.frame(maxWidth: .infinity, alignment: .leading).privacySensitive()
        }
      } compactLeading: { AuralisysMark().fill(.white).frame(width: 22, height: 22).accessibilityLabel("AuraChat") }
      compactTrailing: {
        if context.state.terminal { Image(systemName: context.state.icon).accessibilityLabel(context.state.label) }
        else if context.isStale || context.state.phase == "stale" { Image(systemName: "clock").accessibilityLabel("In attesa di aggiornamenti") }
        else { Text(context.attributes.started, style: .timer).monospacedDigit().frame(maxWidth: 48) }
      } minimal: {
        AuralisysMark().fill(.white).frame(width: 22, height: 22)
          .accessibilityLabel("AuraChat, \(context.isStale && !context.state.terminal ? "In attesa di aggiornamenti" : context.state.label)")
      }
      .widgetURL(context.attributes.chatURL)
    }
  }
  @ViewBuilder private func identity(_ attributes: TurnAttributes, size: CGFloat) -> some View {
    if let data = attributes.avatar, let image = UIImage(data: data) {
      Image(uiImage: image).resizable().scaledToFill().frame(width: size, height: size)
        .clipShape(Circle()).privacySensitive()
    } else {
      AuralisysMark().fill(.white).frame(width: size, height: size)
    }
  }
}

// The two paths from mobile/assets/logo.svg, shared with the app's brand mark.
private struct AuralisysMark: Shape {
  func path(in rect: CGRect) -> Path {
    var path = Path()
    path.move(to: CGPoint(x: 20.0716, y: 6.83395))
    path.addCurve(to: CGPoint(x: 8.38477, y: 26.9715), control1: CGPoint(x: 17.1058, y: 11.8897), control2: CGPoint(x: 8.38477, y: 26.917))
    path.addCurve(to: CGPoint(x: 12.3652, y: 27.0054), control1: CGPoint(x: 8.38477, y: 27.0069), control2: CGPoint(x: 10.176, y: 27.0221))
    path.addLine(to: CGPoint(x: 16.3456, y: 26.975))
    path.addLine(to: CGPoint(x: 18.4964, y: 23.2783))
    path.addLine(to: CGPoint(x: 20.6473, y: 19.5815))
    path.addLine(to: CGPoint(x: 25.0297, y: 19.5237))
    path.addLine(to: CGPoint(x: 29.4123, y: 19.466))
    path.addLine(to: CGPoint(x: 25.3172, y: 12.4191))
    path.addCurve(to: CGPoint(x: 21.1329, y: 5.27439), control1: CGPoint(x: 23.065, y: 8.54324), control2: CGPoint(x: 21.182, y: 5.3281))
    path.addCurve(to: CGPoint(x: 20.0716, y: 6.83395), control1: CGPoint(x: 21.0839, y: 5.22055), control2: CGPoint(x: 20.6063, y: 5.92236))
    path.closeSubpath()
    path.move(to: CGPoint(x: 6.23142, y: 15.9962))
    path.addCurve(to: CGPoint(x: 4.25, y: 19.4616), control1: CGPoint(x: 5.1417, y: 17.8683), control2: CGPoint(x: 4.25, y: 19.4278))
    path.addCurve(to: CGPoint(x: 7.49493, y: 19.5187), control1: CGPoint(x: 4.25, y: 19.4955), control2: CGPoint(x: 5.71016, y: 19.5212))
    path.addLine(to: CGPoint(x: 10.7399, y: 19.5143))
    path.addLine(to: CGPoint(x: 12.348, y: 16.7334))
    path.addCurve(to: CGPoint(x: 14.3398, y: 13.2722), control1: CGPoint(x: 13.2324, y: 15.204), control2: CGPoint(x: 14.1288, y: 13.6464))
    path.addLine(to: CGPoint(x: 14.7236, y: 12.5918))
    path.addLine(to: CGPoint(x: 11.4682, y: 12.592))
    path.addLine(to: CGPoint(x: 8.21284, y: 12.5923))
    path.closeSubpath()
    let scale = min(rect.width / 34, rect.height / 32)
    return path.applying(CGAffineTransform(scaleX: scale, y: scale))
      .offsetBy(dx: rect.minX + (rect.width - 34 * scale) / 2, dy: rect.minY + (rect.height - 32 * scale) / 2)
  }
}
